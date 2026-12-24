// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container's CPU time, its CPUs and its memory nodes are limited by the
//! kernel (Phase 18 step 7b, ADRs 0940 and 0942). The machine has 4 CPUs on
//! two NUMA nodes of 1 GiB, and the disks are `containers-podman`'s: Hull's
//! steps run on busybox's image, which the disk of archives holds as an OCI
//! layout, with the static programs the disk holds, and the last two steps
//! run Podman and Docker Compose as alice.
//!
//! A busy loop under a quota of 50,000 microseconds in each 100,000 uses
//! half a CPU as `hull events --stats` counts it, `cpu.stat` in the container
//! counts the throttled periods and `cpu.max` says the quota. Four busy
//! threads under one CPU's quota use one CPU, not four. A quota of 20 ms
//! with a burst of 20 ms counts a burst for a program that sleeps and then
//! spins, and `cpu.max.burst` says it. `hull update` refuses a period below
//! 1 ms or above 1 s, a quota below 1 ms and a burst above the quota with
//! the kernel's invalid_argument, a quota of -1 takes the cap away, and one
//! given while the loop runs holds it to half a CPU again. Two
//! containers on CPU 0 that spin, one in the idle class, share it as 1,024
//! to 3: the other has at least 98 percent of it. The CPU time of a child that has
//! ended stays in the container's total, which never falls.
//!
//! A container on the CPUs 1 and 3 sees two of them (`nproc`, the affinity
//! mask), runs its busy thread on one of them in ten samples of the
//! machine's `/processes`, moves to CPU 2 with `hull update`, cannot set an
//! affinity to CPU 0, and reads the CPUs in `cpuset.cpus.effective`. CPUs
//! and memory nodes the machine lacks are refused in Docker's words. A
//! container on memory node 1 takes 256 MiB from node 1 and almost none from
//! node 0; one that touches 256 MiB on node 0 has them moved to node 1 within
//! 5 seconds by `hull update --cpuset-mems 1`, with the pattern it wrote
//! still in them. A static Go program that prints `runtime.GOMAXPROCS(0)`
//! under two CPUs of quota prints 2, when the disk was made where the Go
//! toolchain of the ports is; without it that step says it is left out.
//!
//! Podman's `--cpus=1.5` gives `podman stats` a CPU use between 135 and
//! 165 percent and `NanoCpus` 1500000000, and `podman update --cpus=0.5` 35 to
//! 65. A Compose service with `deploy.resources.limits.cpus` of 0.5 starts and
//! its `cpu.max` says 50000 100000.
//!
//! Caps on nested domains, two capped domains below a capped one, are not
//! exercised: Hull makes one domain for each container and none below it,
//! and no program on the disk holds a domain to make one with, so
//! docs/deferred.md keeps that check. Every wait is bounded and every
//! command runs under `timeout`. Each check says what it measured on the
//! serial log. Run the case with `--timeout 1800`.

use super::super::*;
use super::containers_podman::{
    COMPOSE_FILE, DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script,
};

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 1500;

/// The nodes of the machine: two of 1 GiB, which add up to the machine's 2
/// GiB, with CPUs 0 and 1 on the first and 2 and 3 on the second, 21 apart as
/// [`TWO_NODES`] has them.
const NODES: &[&str] = &[
    "-object",
    "memory-backend-ram,id=m0,size=1G",
    "-object",
    "memory-backend-ram,id=m1,size=1G",
    "-numa",
    "node,nodeid=0,cpus=0-1,memdev=m0",
    "-numa",
    "node,nodeid=1,cpus=2-3,memdev=m1",
    "-numa",
    "dist,src=0,dst=1,val=21",
    "-netdev",
    "user,id=n0",
    "-device",
    "virtio-net-pci,netdev=n0",
];

/// The test.
pub const CASE: Case = Case {
    name: "containers-cpu",
    about: "A container's CPU time, CPUs and memory nodes are limited by the kernel (ADRs 0940, 0942) on 4 CPUs on two NUMA nodes: a busy loop under a quota of half a CPU uses half a CPU as hull events --stats counts it, cpu.stat counts the throttled periods and cpu.max says the quota; four busy threads under one CPU use one; a burst is counted and cpu.max.burst says it; hull update refuses a period, quota or burst the kernel refuses and a quota of -1 takes the cap away, and one given while the loop runs caps it again; two containers on CPU 0, one idle, share it by weight; a child's CPU time stays in the total after it ends; a container on CPUs 1 and 3 sees two, runs on them, moves to CPU 2 on update, cannot set an affinity outside them and says them in cpuset.cpus.effective; CPUs and memory nodes the machine lacks are refused in Docker's words; memory node 1 takes 256 MiB from node 1, and a change of the node moves the pages within 5 seconds with the data in them intact; a static Go program under two CPUs of quota sees GOMAXPROCS 2; podman run --cpus=1.5 and podman update --cpus=0.5 show in podman stats and NanoCpus; a Compose service limited to 0.5 CPUs starts with cpu.max 50000 100000",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: NODES,
    script: containers_cpu,
    disks: DISKS,
    second: None,
};

/// The static Linux program the CPU steps run in containers: `spin THREADS
/// [MILLISECONDS]` makes THREADS threads use the CPU until the process has
/// used MILLISECONDS of CPU time, or for good, and `memtouch MIB` writes a
/// pattern over MIB MiB, says `touched`, waits for SIGUSR1 and says whether
/// the pattern is still there.
pub(super) const SPIN_C: &str = r#"// A busy program for the container tests of the CPU.
#define _GNU_SOURCE
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static long cpu_ms;

// The CPU time the process has used in milliseconds, or the clock's when the
// system keeps no CPU time for a process.
static long used_ms(void) {
	struct timespec now;
	if(clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &now) != 0)
		clock_gettime(CLOCK_MONOTONIC, &now);
	return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

// Uses the CPU until the process has used cpu_ms of it more than it had.
static void *burn(void *start) {
	long end = *(long *)start + cpu_ms;
	for(;;) {
		for(volatile int i = 0; i < 100000; i++)
			;
		if(cpu_ms > 0 && used_ms() >= end)
			return NULL;
	}
}

int main(int argc, char **argv) {
	if(argc < 2) {
		fprintf(stderr, "usage: spin THREADS [MILLISECONDS]\n");
		return 2;
	}
	int threads = atoi(argv[1]);
	cpu_ms = argc > 2 ? atol(argv[2]) : 0;
	long start = used_ms();
	pthread_t others[64];
	int made = 0;
	for(int i = 1; i < threads && i < 64; i++)
		if(pthread_create(&others[made], NULL, burn, &start) == 0)
			made++;
	burn(&start);
	for(int i = 0; i < made; i++)
		pthread_join(others[i], NULL);
	return 0;
}
"#;

/// See [`SPIN_C`].
pub(super) const MEMTOUCH_C: &str = r#"// Memory for the container tests of the memory nodes.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

// The byte at offset i of the pattern: not the same in two pages.
static unsigned char pattern(size_t i) {
	return (unsigned char)((i >> 12) * 31 + (i & 4095) + 7);
}

int main(int argc, char **argv) {
	if(argc < 2) {
		fprintf(stderr, "usage: memtouch MIB\n");
		return 2;
	}
	size_t size = (size_t)atol(argv[1]) << 20;
	unsigned char *memory = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	if(memory == MAP_FAILED) {
		perror("memtouch: mmap");
		return 1;
	}
	sigset_t usr1;
	sigemptyset(&usr1);
	sigaddset(&usr1, SIGUSR1);
	sigprocmask(SIG_BLOCK, &usr1, NULL);
	for(size_t i = 0; i < size; i++)
		memory[i] = pattern(i);
	printf("touched\n");
	fflush(stdout);
	int signal_number;
	sigwait(&usr1, &signal_number);
	for(size_t i = 0; i < size; i++) {
		if(memory[i] != pattern(i)) {
			printf("corrupt at %zu\n", i);
			return 1;
		}
	}
	printf("intact\n");
	fflush(stdout);
	for(;;)
		sigwait(&usr1, &signal_number);
}
"#;

/// The Go program of the GOMAXPROCS step, and its module.
const GO_SOURCE: &str = "package main

import (
	\"fmt\"
	\"runtime\"
)

func main() {
	fmt.Println(runtime.GOMAXPROCS(0))
}
";
const GO_MODULE: &str = "module gomaxprocs\n\ngo 1.25\n";

/// The helpers of the steps that run Hull on busybox's layer, and the steps'
/// own checks. A step of Hull's runs a bundle of busybox's layer made from
/// `hull spec --rootless`, with what a step adds: the disk at /probe,
/// read-only, and what it names of `linux.resources`.
pub(super) const HULL_HELPERS: &str = r#"store=$HOME/containers
bundles=$HOME/bundles
rm -rf "$bundles"
mkdir -p "$store" "$bundles"
# millis: the milliseconds since the machine started, which a clock that is
# set meanwhile does not change.
millis() {
	echo $(( $(sed -n 's/^uptime_ns: //p' /processes/uptime) / 1000000 ))
}
# bundle NAME ARGS RESOURCES [MOUNTS]: a bundle of busybox's layer that runs
# sh with ARGS (a JSON list's items), with RESOURCES (members of
# linux, each ending with a comma) and MOUNTS (members of the list of mounts,
# each ending with a comma) added, and the disk at /probe.
bundle() {
	b=$bundles/$1
	mkdir -p "$b"
	(cd "$b" && timeout -k 2 30 hull spec --rootless) || return 1
	probe="{\"destination\": \"/probe\", \"type\": \"bind\", \"source\": \"$disk\", \"options\": [\"rbind\", \"ro\"]}"
	sed -e 's/"terminal": true/"terminal": false/' \
		-e "s|\"sh\"\$|\"sh\", $2|" \
		-e "s|\"path\": \"rootfs\"|\"path\": \"$store/layers/$layer\"|" \
		-e "s|\"mounts\": \\[|\"mounts\": [$4$probe,|" \
		-e "s|\"linux\": {|\"linux\": {$3|" \
		"$b/config.json" > "$b/config.edited" && mv "$b/config.edited" "$b/config.json"
}
# up NAME: the container created and started, its output in NAME.log.
up() {
	timeout -k 2 60 hull create --bundle "$bundles/$1" "$1" > "$out/$1.log" 2>&1 < /dev/null
	timeout -k 2 60 hull start "$1" > "$out/$1.start" 2>&1 < /dev/null
}
# down NAME: the container ended and removed.
down() {
	timeout -k 2 60 hull delete --force "$1" > /dev/null 2>&1 < /dev/null
}
# running NAME: within 30 s, hull state says the container runs.
running() {
	i=0
	while [ $i -lt 30 ]; do
		timeout -k 2 30 hull state "$1" 2> /dev/null | grep -q '"status": "running"' && return 0
		sleep 1
		i=$((i + 1))
	done
	return 1
}
# sample NAME: the nanoseconds of CPU time the container has used, as hull
# events --stats counts them, and the milliseconds since the machine started
# in the middle of the call.
sample() {
	first=$(millis)
	used=$(timeout -k 2 30 hull events --stats "$1" 2> /dev/null | sed -n 's/.*"usage":{"total":\([0-9]*\).*/\1/p' | head -n 1)
	last=$(millis)
	echo "${used:-0} $(( (first + last) / 2 ))"
}
# usage BEFORE AFTER: the part of one CPU, in thousandths, that the container
# used between two samples.
usage() {
	echo "$1 $2" | awk '{ if ($4 <= $2) print "n/a"; else printf "%d\n", ($3 - $1) / 1000 / ($4 - $2) }'
}
# within STEP LOW HIGH VALUE: VALUE is a number from LOW to HIGH.
within() {
	if [ "$4" -ge "$2" ] 2> /dev/null && [ "$4" -le "$3" ] 2> /dev/null; then pass "$1" "$4 (from $2 to $3)"; else fail "$1" "measured '$4', wanted from $2 to $3"; fi
}
# refused STEP TEXT: the last run failed and said TEXT.
refused() {
	if [ "$code" != 0 ] && grep -q -F -e "$2" "$out/$run_name.out"; then pass "$1" "exit $code: $(grep -F -e "$2" "$out/$run_name.out" | head -n 1)"; else fail "$1" "wanted a failure that says '$2', exit $code: $(tail -n 3 "$out/$run_name.out" | tr '\n' ' ')"; fi
}
# machine_pid NAME: the machine's number of the container's first process.
machine_pid() {
	timeout -k 2 30 hull ps --format json "$1" | tr -d '[]' | cut -d, -f1
}
# unpack: busybox's layer, a snapshot in the person's store, from the OCI
# layout on the disk.
unpack() {
	run unpack hull image unpack "$disk/busybox-layout" "$store"
	layer=$(sed -n 1p "$out/unpack.out")
	if [ -x "$store/layers/$layer/bin/busybox" ]; then pass unpack "$layer"; else fail unpack "no busybox in the layer '$layer': $(tail -n 2 "$out/unpack.out" | tr '\n' ' ')"; fi
}
"#;

/// The steps of this case.
pub(super) const SCRIPT: &str = r#"seconds=120
unpack
busy='"-c", "while :; do :; done"'
nodes=/processes/meminfo
# node_free N: the KiB free on memory node N.
node_free() {
	sed -n "s/^node$1_free: \([0-9]*\) KiB\$/\1/p" "$nodes"
}
# cpus_seen PID: the CPUs the process's threads ran on in ten samples 0.2 s
# apart, once each, on one line.
cpus_seen() {
	n=0
	while [ $n -lt 10 ]; do
		sed -n 's/.* cpu=\([0-9]*\) .*/\1/p' "/processes/$1/threads"
		sleep 0.2
		n=$((n + 1))
	done | sort -u | tr '\n' ' '
}
# only STEP ALLOWED SEEN: SEEN is one number or more, each of ALLOWED.
only() {
	if [ -n "$3" ] && echo "$3" | awk -v allowed=" $2 " '{ for (i = 1; i <= NF; i++) if (!index(allowed, " " $i " ")) bad = 1 } END { exit bad }'; then pass "$1" "CPUs $3 of $2"; else fail "$1" "CPUs seen '$3', allowed $2"; fi
}

# 1. Quota: 50,000 us in each 100,000 us is half a CPU, counted as hull
# events --stats counts it, with the periods throttled in cpu.stat.
cap='"resources": {"cpu": {"quota": 50000, "period": 100000}},'
bundle quota "$busy" "$cap" || fail quota-bundle "no bundle"
up quota
if running quota; then pass quota-running "state says running"; else fail quota-running "$(tail -n 2 "$out/quota.log" | tr '\n' ' ')"; fi
sleep 1
before=$(sample quota)
sleep 3
after=$(sample quota)
within quota-half 450 550 "$(usage "$before" "$after")"
run quota-stat hull exec quota cat /sys/fs/cgroup/cpu.stat
atleast quota-throttled-periods 20 "$(sed -n 's/^nr_throttled //p' "$out/quota-stat.out")"
atleast quota-throttled-usec 1 "$(sed -n 's/^throttled_usec //p' "$out/quota-stat.out")"
run quota-max hull exec quota cat /sys/fs/cgroup/cpu.max
check quota-cpu-max '^50000 100000$' "$out/quota-max.out"

# 5. Limits: what the kernel refuses is refused with its word, and a quota of
# -1 takes the cap away, so that the loop uses a whole CPU.
run period-low hull update --cpu-period 500 quota
refused period-low "its CPU time cap: invalid_argument"
run period-high hull update --cpu-period 2000000 quota
refused period-high "its CPU time cap: invalid_argument"
run quota-low hull update --cpu-quota 500 quota
refused quota-low "its CPU time cap: invalid_argument"
run burst-high hull update --cpu-burst 60000 quota
refused burst-high "its CPU time cap: invalid_argument"
run quota-off hull update --cpu-quota -1 quota
exits quota-off 0
sleep 1
before=$(sample quota)
sleep 3
after=$(sample quota)
within quota-removed 900 1100 "$(usage "$before" "$after")"
# A cap that comes while the loop runs alone on its CPU, where no other
# thread has it give the CPU up, holds from then on.
run quota-back hull update --cpu-quota 50000 quota
exits quota-back 0
sleep 1
before=$(sample quota)
sleep 3
after=$(sample quota)
within quota-back-half 450 550 "$(usage "$before" "$after")"
down quota

# 2. Threads: four busy threads under the quota of one CPU use one CPU.
cap='"resources": {"cpu": {"quota": 100000, "period": 100000}},'
bundle threads '"-c", "exec /probe/spin 4"' "$cap" || fail threads-bundle "no bundle"
up threads
if running threads; then pass threads-running "state says running"; else fail threads-running "$(tail -n 2 "$out/threads.log" | tr '\n' ' ')"; fi
sleep 1
before=$(sample threads)
sleep 3
after=$(sample threads)
within threads-one-cpu 900 1100 "$(usage "$before" "$after")"
down threads

# 3. Burst: a quota of 20 ms in each 100 ms with a burst of 20 ms. The
# container sleeps for a second, so that quota goes unused, and then spins
# for 300 ms of CPU time.
cap='"resources": {"cpu": {"quota": 20000, "period": 100000, "burst": 20000}},'
bundle burst '"-c", "sleep 1; /probe/spin 1 300; sleep 3600"' "$cap" || fail burst-bundle "no bundle"
up burst
if running burst; then pass burst-running "state says running"; else fail burst-running "$(tail -n 2 "$out/burst.log" | tr '\n' ' ')"; fi
sleep 6
run burst-stat hull exec burst cat /sys/fs/cgroup/cpu.stat
atleast burst-nr-bursts 1 "$(sed -n 's/^nr_bursts //p' "$out/burst-stat.out")"
atleast burst-usec 1 "$(sed -n 's/^burst_usec //p' "$out/burst-stat.out")"
run burst-max hull exec burst cat /sys/fs/cgroup/cpu.max.burst
check burst-cpu-max-burst '^20000$' "$out/burst-max.out"
down burst

# 6. Idle: two containers on CPU 0 that spin, one of them in the idle class.
# The other gets nearly all of the CPU.
bundle normal "$busy" '"resources": {"cpu": {"cpus": "0"}},' || fail normal-bundle "no bundle"
bundle idler "$busy" '"resources": {"cpu": {"cpus": "0", "idle": 1}},' || fail idler-bundle "no bundle"
up normal
up idler
if running normal && running idler; then pass idle-running "both run"; else fail idle-running "state does not say running for both"; fi
sleep 1
before=$(sample normal)
before_idle=$(sample idler)
sleep 3
after=$(sample normal)
after_idle=$(sample idler)
atleast idle-normal 980 "$(usage "$before" "$after")"
within idle-idler 0 20 "$(usage "$before_idle" "$after_idle")"
down normal
down idler

# 7. CPU time after the end of a process: the child spins for a second and
# ends, and the total stays at least that and never falls.
bundle ended '"-c", "/probe/spin 1 1000; sleep 3600"' '' || fail ended-bundle "no bundle"
up ended
if running ended; then pass ended-running "state says running"; else fail ended-running "$(tail -n 2 "$out/ended.log" | tr '\n' ' ')"; fi
sleep 5
first=$(sample ended | cut -d' ' -f1)
sleep 1
second=$(sample ended | cut -d' ' -f1)
sleep 1
third=$(sample ended | cut -d' ' -f1)
atleast ended-total 1000000000 "$first"
if [ "$first" -le "$second" ] 2> /dev/null && [ "$second" -le "$third" ] 2> /dev/null; then pass ended-never-falls "$first $second $third"; else fail ended-never-falls "$first $second $third"; fi
down ended

# 8. CPU set: CPUs 1 and 3 are two CPUs to the container, its busy thread
# runs on them, and a change moves it.
bundle cpuset "$busy" '"resources": {"cpu": {"cpus": "1,3"}},' || fail cpuset-bundle "no bundle"
up cpuset
if running cpuset; then pass cpuset-running "state says running"; else fail cpuset-running "$(tail -n 2 "$out/cpuset.log" | tr '\n' ' ')"; fi
run cpuset-nproc hull exec cpuset nproc
check cpuset-nproc '^2$' "$out/cpuset-nproc.out"
run cpuset-mask hull exec cpuset sh -c 'taskset -p $$'
check cpuset-mask "affinity mask: a\$" "$out/cpuset-mask.out"
run cpuset-outside hull exec cpuset sh -c 'taskset 1 true'
refused cpuset-outside "Invalid argument"
run cpuset-effective hull exec cpuset cat /sys/fs/cgroup/cpuset.cpus.effective
check cpuset-effective '^1,3$' "$out/cpuset-effective.out"
pid=$(machine_pid cpuset)
only cpuset-runs-on "1 3" "$(cpus_seen "$pid")"
run cpuset-update hull update --cpuset-cpus 2 cpuset
exits cpuset-update 0
sleep 1
only cpuset-moved 2 "$(cpus_seen "$pid")"
run cpuset-effective-after hull exec cpuset cat /sys/fs/cgroup/cpuset.cpus.effective
check cpuset-effective-after '^2$' "$out/cpuset-effective-after.out"

# 9. Refusals: a CPU or a node the machine lacks, in Docker's words.
run cpus-lacking hull update --cpuset-cpus 0-63 cpuset
refused cpus-lacking "Requested CPUs are not available - requested 0-63, available: 0-3"
run mems-lacking hull update --cpuset-mems 5 cpuset
refused mems-lacking "Requested memory nodes are not available - requested 5, available: 0-1"
down cpuset

# 10. Memory nodes: a container on node 1 takes its memory from node 1.
bundle node1 '"-c", "exec /probe/memtouch 256"' '"resources": {"cpu": {"mems": "1"}},' || fail node1-bundle "no bundle"
node0_before=$(node_free 0)
node1_before=$(node_free 1)
up node1
waits node1-touched 120 grep -x touched "$out/node1.log"
node0_after=$(node_free 0)
node1_after=$(node_free 1)
atleast node1-fell 245760 "$((node1_before - node1_after))"
atmost node0-kept 16384 "$((node0_before - node0_after))"
down node1

# 14. Page migration: the pages of 256 MiB on node 0 move to node 1 when the
# container's nodes change, and what they hold is what was written.
bundle moved '"-c", "exec /probe/memtouch 256"' '"resources": {"cpu": {"mems": "0"}},' || fail moved-bundle "no bundle"
up moved
waits moved-touched 120 grep -x touched "$out/moved.log"
node0_before=$(node_free 0)
node1_before=$(node_free 1)
run moved-update hull update --cpuset-mems 1 moved
exits moved-update 0
tries=0
node0_gain=0
node1_loss=0
while [ $tries -lt 10 ]; do
	sleep 0.5
	node0_gain=$(($(node_free 0) - node0_before))
	node1_loss=$((node1_before - $(node_free 1)))
	if [ "$node0_gain" -ge 245760 ] && [ "$node1_loss" -ge 245760 ]; then break; fi
	tries=$((tries + 1))
done
atleast moved-node1-fell 245760 "$node1_loss"
atleast moved-node0-rose 245760 "$node0_gain"
run moved-verify hull kill moved USR1
exits moved-verify 0
waits moved-intact 60 grep -x intact "$out/moved.log"
down moved

# 11. Go: a static Go program that reads the quota. It is on the disk when the
# disk was made where the toolchain of the Go port is.
if [ -x "$disk/gomaxprocs" ]; then
	bundle gomax '"-c", "exec /probe/gomaxprocs"' '"resources": {"cpu": {"quota": 200000, "period": 100000}},' || fail gomax-bundle "no bundle"
	run gomax hull run --bundle "$bundles/gomax" gomax
	check gomax-two '^2$' "$out/gomax.out"
else
	log "go-gomaxprocs left out: the disk has no Go program, as it was made without the Go port's toolchain"
fi

# 12. Podman: --cpus is a quota, and podman stats shows the use of CPUs.
# Two busy loops, as one uses one CPU at most. podman stats --no-stream
# gives the average since the container started, so the use now is the
# second report of a stream, over its 3 seconds.
seconds=300
run load-busybox podman load -i "$disk/busybox.tar"
check load-busybox "^Loaded image: $busybox\$" "$out/load-busybox.out"
run cpus-run podman run -d --name cpus1 --cpus=1.5 $busybox sh -c 'while :; do :; done & while :; do :; done'
exits cpus-run 0
run cpus-nano podman inspect cpus1 --format '{{.HostConfig.NanoCpus}}'
check cpus-nano '^1500000000$' "$out/cpus-nano.out"
# cpu_now LEAST MOST: cpus1's use now, in percent, is within LEAST and MOST.
cpu_now="timeout -k 2 15 podman stats --no-reset --interval 3 --format '{{.CPUPerc}}' cpus1 | sed -n '2{p;q}' | tr -d % | awk -v least=\"\$0\" -v most=\"\$1\" '{ print; ok = (\$1 >= least && \$1 <= most) } END { exit !ok }'"
waits_on cpus1 cpus-stats 120 sh -c "$cpu_now" 135 165
run cpus-update podman update --cpus=0.5 cpus1
exits cpus-update 0
waits_on cpus1 cpus-stats-half 120 sh -c "$cpu_now" 35 65
run cpus-rm podman rm -f cpus1
exits cpus-rm 0

# 13. Compose: a limit of 0.5 CPUs on a service is a quota, not a refusal.
seconds=1200
mkdir -p "$HOME/cpu-demo"
cat > "$HOME/cpu-demo/compose.yaml" <<EOF
services:
  svc:
    image: $busybox
    command: sleep 3600
    deploy:
      resources:
        limits:
          cpus: "0.5"
EOF
run compose-up podman compose -f "$HOME/cpu-demo/compose.yaml" up -d
exits compose-up 0
seconds=120
run compose-max podman exec cpu-demo-svc-1 cat /sys/fs/cgroup/cpu.max
check compose-cpu-max '^50000 100000$' "$out/compose-max.out"
seconds=600
run compose-down podman compose -f "$HOME/cpu-demo/compose.yaml" down
exits compose-down 0
"#;

/// Writes the case's script and programs into `staged`, the folder of the
/// disk of archives: the script, `spin` and `memtouch`, and `gomaxprocs`
/// where the Go port's toolchain is.
pub(super) fn stage(ctx: &Ctx, staged: &Path) -> Result<(), String> {
    let script = super::containers_podman::script("containers-cpu", &script_body())?;
    let file = staged.join("run-cpu.sh");
    std::fs::write(&file, script).map_err(|err| format!("writing {}: {err}", file.display()))?;
    for (name, text) in [("spin", SPIN_C), ("memtouch", MEMTOUCH_C)] {
        super::containers_runtime::build_static_c(ctx, name, text, &staged.join(name))?;
    }
    go_program(ctx, &staged.join("gomaxprocs"))
}

/// The body of the script: the helpers and the steps.
fn script_body() -> String {
    format!("{HULL_HELPERS}{SCRIPT}")
}

/// Builds the Go program for Linux with the Go port's toolchain, which also
/// builds for the system Linux programs run on, or says on the standard error
/// that the disk goes without it.
fn go_program(ctx: &Ctx, program: &Path) -> Result<(), String> {
    let Some(toolchain) = crate::ports::find_toolchain(ctx)
        .ok()
        .filter(|toolchain| crate::golang::go_root(toolchain).join("bin/go").exists())
    else {
        eprintln!("    No Go toolchain of the ports, so no gomaxprocs for containers-cpu.");
        return Ok(());
    };
    let folder = ctx.target.join("containers-cpu").join("gomaxprocs");
    std::fs::create_dir_all(&folder)
        .map_err(|err| format!("making {}: {err}", folder.display()))?;
    for (name, text) in [("main.go", GO_SOURCE), ("go.mod", GO_MODULE)] {
        let file = folder.join(name);
        std::fs::write(&file, text).map_err(|err| format!("writing {}: {err}", file.display()))?;
    }
    let mut build = crate::golang::go_command(ctx, &toolchain);
    build
        .env("GOOS", "linux")
        .env("CGO_ENABLED", "0")
        .args(["build", "-o"])
        .arg(program)
        .arg(".")
        .current_dir(&folder);
    host_tool(&mut build).map(drop)
}

fn containers_cpu(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, false)?;
    install(vm, COMPOSE_FILE, false)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    first_run(vm, "docker-compose --version", "Docker Compose version v5.8.1")?;
    run_script(vm, "run-cpu.sh", "containers-cpu", RUN_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::super::containers_podman::unbounded_calls;
    use super::*;

    #[test]
    fn the_nodes_add_up_to_the_machines_memory_and_hold_two_cpus_each() {
        assert_eq!(CASE.memory, "2G");
        let sizes = NODES.iter().filter(|arg| arg.starts_with("memory-backend-ram")).count();
        assert_eq!(sizes, 2);
        assert!(NODES.iter().all(|arg| !arg.starts_with("memory-backend-ram") || arg.ends_with("size=1G")));
        assert!(NODES.contains(&"node,nodeid=0,cpus=0-1,memdev=m0"));
        assert!(NODES.contains(&"node,nodeid=1,cpus=2-3,memdev=m1"));
        assert_eq!(CASE.cpus, 4);
    }

    #[test]
    fn every_call_of_hull_and_podman_is_bounded_by_timeout() {
        assert_eq!(unbounded_calls(&script_body()), Vec::<String>::new());
    }

    #[test]
    fn each_loop_of_the_script_counts_to_a_bound() {
        let body = script_body();
        for line in body.lines().filter(|line| line.trim_start().starts_with("while ")) {
            assert!(line.contains("-lt "), "{line}");
        }
        assert!(!body.contains("while :") || body.contains("while :; do :; done"));
        for wait in body.lines().filter(|line| line.starts_with("waits")) {
            let seconds: u64 = wait.split(' ').find_map(|word| word.parse().ok()).unwrap();
            assert!((1..=300).contains(&seconds), "{wait}");
        }
        const { assert!(RUN_SECONDS < 3600) };
    }

    #[test]
    fn the_numbers_are_the_designs() {
        for number in [
            "within quota-half 450 550",
            "atleast quota-throttled-periods 20",
            "within threads-one-cpu 900 1100",
            "\"quota\": 20000, \"period\": 100000, \"burst\": 20000",
            "check burst-cpu-max-burst '^20000$'",
            "atleast idle-normal 980",
            "atleast ended-total 1000000000",
            "check cpuset-nproc '^2$'",
            "atleast node1-fell 245760",
            "atmost node0-kept 16384",
            "atleast moved-node1-fell 245760",
            "atleast moved-node0-rose 245760",
            "within quota-removed 900 1100",
        ] {
            assert!(SCRIPT.contains(number), "{number}");
        }
        assert!(SCRIPT.contains("Requested CPUs are not available - requested 0-63, available: 0-3"));
        // The kernel's refusal of a cap, in the words hull gives it.
        let kernel = include_str!("../../../../../userspace/programs/systools/src/hull/assemble/kernel.rs");
        assert!(kernel.contains(r#".map_err(failed("its CPU time cap"))"#));
        assert_eq!(SCRIPT.matches(r#""its CPU time cap: invalid_argument""#).count(), 4);
        assert!(SCRIPT.contains(
            "Requested memory nodes are not available - requested 5, available: 0-1"
        ));
        // 240 MiB in KiB, and 16 MiB.
        assert_eq!((240 * 1024, 16 * 1024), (245_760, 16_384));
    }

    #[test]
    fn the_steps_run_in_the_order_of_the_design_where_a_container_is_shared() {
        let at = |text: &str| SCRIPT.find(text).unwrap_or_else(|| panic!("no {text}"));
        // The limits are tried on the container of the quota step, before it ends.
        assert!(at("# 1. Quota") < at("# 5. Limits") && at("# 5. Limits") < at("down quota"));
        assert!(at("# 8. CPU set") < at("# 9. Refusals") && at("# 9. Refusals") < at("down cpuset"));
        assert!(at("# 10. Memory nodes") < at("# 14. Page migration"));
        assert!(at("# 11. Go") < at("# 12. Podman") && at("# 12. Podman") < at("# 13. Compose"));
    }

    #[test]
    fn the_programs_the_script_runs_are_the_ones_the_disk_gets() {
        for program in ["/probe/spin", "/probe/memtouch", "/probe/gomaxprocs"] {
            assert!(SCRIPT.contains(program), "{program}");
        }
        assert!(SPIN_C.contains("usage: spin THREADS [MILLISECONDS]"));
        assert!(MEMTOUCH_C.contains("\"touched\\n\"") && MEMTOUCH_C.contains("\"intact\\n\""));
        assert!(GO_SOURCE.contains("runtime.GOMAXPROCS(0)"));
        assert!(HULL_HELPERS.contains("$disk/busybox-layout"));
    }

    #[test]
    fn the_script_reads_the_lines_the_kernel_and_hull_write() {
        // The node lines of /processes/meminfo and the thread lines of
        // /processes/N/threads, as the kernel writes them.
        let procfs = include_str!("../../../../../kernel/radix/src/fs/procfs.rs");
        assert!(procfs.contains("\"node{node}_free: {} KiB\""));
        assert!(procfs.contains("number={} run={} cpu={} user_ns="));
        assert!(SCRIPT.contains("^node$1_free: \\([0-9]*\\) KiB"));
        assert!(SCRIPT.contains("s/.* cpu=\\([0-9]*\\) .*/\\1/p"));
        // And the statistics line of hull events.
        let stats = include_str!("../../../../../userspace/programs/systools/src/hull/stats.rs");
        assert!(stats.contains("{\"cpu\":{\"usage\":{\"total\":"));
        assert!(HULL_HELPERS.contains("\"usage\":{\"total\":"));
    }
}
