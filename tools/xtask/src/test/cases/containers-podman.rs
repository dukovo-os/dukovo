// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Podman, built for Radix, runs Linux containers for a person without
//! root, with Hull and hull-monitor under it and hull-network and hull-dns
//! as its networks (Phase 18, ADRs 0641 to 0644). Dukovo's root is on a
//! disk grown to 3 GiB, a second disk holds the `.dkv` files of the Podman
//! and Docker Compose bundles, and a third holds the fixture images as OCI
//! archives, the scripts of the four Podman cases and their files
//! (credits/oci-fixtures.md). Alice installs the bundle for herself and
//! allows Podman to run with her access at its first run. The script on the
//! third disk then runs as her, one line for each check on the serial log,
//! each with what it measured, and all its steps whatever failed before.
//!
//! Podman's `info` names hull, hull-monitor, hull-network as netavark, the
//! btrfs driver and the rootless id mappings. busybox and alpine load from
//! their archives. Alpine runs `cat /etc/os-release`, as user 33, with an
//! environment variable and a working folder, and exits with the status 3
//! of `sh -c 'exit 3'`. A detached container is listed by `ps`, has its
//! output in `logs`, `logs -f` follows it for a few seconds, `exec`
//! and `top` see it, `stats --no-stream` says its memory is above 0, and `stop`
//! and `rm` end it. A folder of hers bound at /data takes a file that the
//! container's root gives the owner 33 and that she owns outside; a named
//! volume survives `rm` and a second container reads it. busybox's httpd
//! behind `-p 8080:80` answers at 127.0.0.1:8080. `podman network create`
//! makes net1, on which one container reaches the other's httpd and looks
//! it up by name and by alias, while a container on `default` cannot find either. A
//! memory limit of 64m shows in memory.max and refuses a hog that sorts 100
//! MB and one that writes them to /dev/shm, which otherwise holds as much
//! as `--shm-size` says, and an end at the limit by SIGKILL is told as out
//! of memory. An internal network answers for no outside name and publishes
//! no port, a limit of 16 processes shows in pids.max and holds 40 `sleep`s to
//! 16. `podman build` of a Containerfile with a RUN and a COPY runs and
//! root owns what they wrote in the image, `save` and `load` make a round
//! trip, `diff` lists a file a container added and `commit` keeps it and
//! its owner, and `docker run` and `docker ps` do what Podman's do. A
//! container with `--restart on-failure:2` that fails runs three times. A
//! container's startup health check passes and hands over to its regular
//! check, which says healthy, and unhealthy once the file it tests is gone.
//! For a Debian container, whose image has no ps, `podman top` prints psgo's
//! default columns and the descriptors pid, ppid, capeff and seccomp as psgo
//! names them, from what Hull says of the processes; for an alpine
//! container, `podman top -ef` runs the image's own ps.
//!
//! Then the test types, in her pane, `podman run -it` of a shell that reads
//! a line, so that the terminal's echo and the container's input go through
//! a pty. The pod step of the design waits for the Kubernetes pause image,
//! which no registry ob fetches from serves now, and the signature step for
//! a registry that serves signatures, which an OCI archive has none of
//! (docs/deferred.md).
//!
//! The steps wait at most 3000 seconds in all and the case may need more
//! than the default budget without KVM: run it with `--timeout 4500`. Each
//! check says what it measured on the serial log, `containers-podman: ok
//! STEP: ...` or `FAILED STEP: ...`, and the last line says `every step
//! passed` or names the steps that did not.

use super::super::container_fixtures;
use super::super::*;

/// The labels of the two disks after the root, and where Spark mounts them:
/// the second and the third virtio disks.
pub(in crate::test) const BUNDLES_LABEL: &str = "PODMAN";
pub(in crate::test) const ARCHIVES_LABEL: &str = "ARCHIVES";
pub(super) const BUNDLES: &str = "/volumes/vdb";
pub(in crate::test) const ARCHIVES: &str = "/volumes/vdc";

/// The start of the names of the bundle files the first disk holds, which
/// the shared disk of bundles leaves out.
pub(in crate::test) const BUNDLE_PREFIXES: [&str; 2] = ["io.podman.podman-", "com.docker.compose-"];

/// The bundle files, from the recipes' versions.
pub(in crate::test) const PODMAN_FILE: &str = "io.podman.podman-6.2.1.dkv";
pub(super) const COMPOSE_FILE: &str = "com.docker.compose-5.8.1.dkv";

/// The disks' sizes in KiB: 64 MiB for the bundles of Podman and Compose,
/// which hold 31 MB together, and 448 MiB for the archives of seven images
/// and the scripts, about 270 MiB.
pub(in crate::test) const BUNDLES_KIB: u64 = 64 * 1024;
pub(in crate::test) const ARCHIVES_KIB: u64 = 448 * 1024;

/// The room after the root the image makes, which is 512 MiB: with it the
/// root has 3 GiB, for the bundles and the layers of every image of a case.
pub(in crate::test) const ROOM_KIB: u64 = 2560 * 1024;

/// Dukovo's root on a copy of the test image with room after it, then the
/// disks of bundles and of archives. Every Podman case boots from these.
pub(super) const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: ROOM_KIB,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    podman_files_disk(BUNDLES_KIB, BUNDLES_LABEL),
    container_archives_disk(ARCHIVES_KIB, ARCHIVES_LABEL),
];

/// How long the script may take, in seconds, and how long the first
/// run of a command may take to ask its question and answer.
const RUN_SECONDS: u64 = 3000;
const FIRST_RUN_SECONDS: u64 = 300;

/// The test.
pub const CASE: Case = Case {
    name: "containers-podman",
    about: "Podman, built for Radix, runs Linux containers for a person without root on Hull (ADRs 0641 to 0644), from fixture images loaded from OCI archives: podman info names hull, hull-monitor, hull-network as netavark, the btrfs driver and the rootless id mappings; alpine runs as user 33 with an environment variable and a working folder, /dev/shm is a memory filesystem, and exits with 3; a detached container is listed, logged, followed, entered, topped and measured by stats with memory above 0, stopped and removed; a folder bound at /data takes a file the container gives the owner 33 and alice owns it outside; a named volume survives rm; a published port answers at 127.0.0.1; on a network made with podman network create one container reaches another's httpd and looks it up by name and by alias, and one on default finds neither; a memory limit and a limit of processes show in the container's cgroup and hold; podman build runs a Containerfile with RUN and COPY whose files root owns in the image; save and load round trip and diff lists a file a container added, commit keeps it and its owner; docker runs as podman; a restart policy on-failure:2 runs a failing container three times; a startup health check hands over to the regular one, which says healthy and then unhealthy; podman top of an image without ps prints psgo's default columns and the descriptors asked for, and podman top -ef runs alpine's ps; and podman run -it echoes through a pty",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, as containers-network has it, for the published port's
    // traffic from the machine to itself.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: containers_podman,
    disks: DISKS,
    second: None,
};

/// The checks every script of the Podman cases starts with. A step prints
/// nothing when it passes but a line in the summary and on the kernel's log
/// with what it measured; a step that fails prints three lines on the screen
/// too, and the script goes on, so that one run shows every failed step.
/// The case's name is `$case`, which the script sets first.
const PRELUDE: &str = r#"disk=$(cd "$(dirname "$0")" && pwd)
out=/tmp/$case
summary=/tmp/$case.txt
own=$(id -u)
: > "$summary"
rm -rf "$out"
mkdir -p "$out"
failed=0
failures=
seconds=120
# log TEXT: TEXT in the kernel's log, which the test's serial log keeps
# whole, though the screen scrolls. The kernel keeps the first 256 bytes of
# a write to /devices/kmsg (WRITE_MAX), and an error's cause is often at its
# end, so a longer TEXT goes in pieces of 200 bytes, each a line after the
# case's name, every piece after the first marked "..".
log() {
	{ printf '%s' "$1" | tr '\n' ' '; echo; } | fold -b -w 200 | {
		IFS= read -r piece
		printf '%s\n' "$case: $piece" > /devices/kmsg
		while IFS= read -r piece; do
			printf '%s\n' "$case: .. $piece" > /devices/kmsg
		done
	}
}
# pass STEP MEASURED, fail STEP MEASURED: the result of a step. The screen
# gets a failure without dollar signs, which the test takes for the prompt
# that ends the script.
pass() {
	echo "$case: ok $1: $2" >> "$summary"
	log "ok $1: $2"
}
fail() {
	failed=$((failed + 1))
	failures="$failures $1"
	echo "$case: FAILED $1: $2" >> "$summary"
	log "FAILED $1: $2"
	echo "FAILED $1: $2" | tr -d '$' | tr '\n' ' ' | fold -w 56 | head -n 3 | sed "s/^/$case: /"
}
# shows FILE: the first lines of FILE in the kernel's log, after a
# failure: the cause is there (a Go panic's message is above its stack,
# whose end is all the failure's own line has room for).
shows() {
	head -n 8 "$1" 2> /dev/null | while IFS= read -r shown; do log "  | $shown"; done
}
# check STEP PATTERN FILE: a line of FILE matches PATTERN.
check() {
	line=$(grep -E -e "$2" "$3" 2> /dev/null | head -n 1)
	if [ -n "$line" ]; then pass "$1" "$line"; else fail "$1" "/$2/ not in $(basename "$3"): $(tail -n 2 "$3" 2>&1 | tr '\n' ' ')"; shows "$3"; fi
}
# lacks STEP PATTERN FILE: no line of FILE matches PATTERN.
lacks() {
	if grep -E -e "$2" "$3" > /dev/null 2>&1; then fail "$1" "/$2/ is in $(basename "$3")"; else pass "$1" "no line of $(basename "$3") matches /$2/"; fi
}
# matches STEP PATTERN VALUE: VALUE matches PATTERN.
matches() {
	if echo "$3" | grep -E -e "$2" > /dev/null; then pass "$1" "$3"; else fail "$1" "/$2/ not in: $3"; fi
}
# equals STEP WANT VALUE.
equals() {
	if [ "$3" = "$2" ]; then pass "$1" "$3"; else fail "$1" "wanted '$2', measured '$3'"; fi
}
# atleast STEP LEAST VALUE, atmost STEP MOST VALUE: a count.
atleast() {
	if [ "$3" -ge "$2" ] 2> /dev/null; then pass "$1" "$3 (at least $2)"; else fail "$1" "measured '$3', wanted at least $2"; fi
}
atmost() {
	if [ "$3" -le "$2" ] 2> /dev/null; then pass "$1" "$3 (at most $2)"; else fail "$1" "measured '$3', wanted at most $2"; fi
}
# run STEP COMMAND...: the command, for at most $seconds, with its output
# and a last line of its status in $out/STEP.out; the status is $code.
run() {
	run_name=$1
	shift
	timeout -k 2 "$seconds" "$@" > "$out/$run_name.out" 2>&1 < /dev/null
	code=$?
	echo "exit-status: $code" >> "$out/$run_name.out"
}
# exits STEP WANT: the last run ended with the status WANT.
exits() {
	if [ "$code" = "$2" ]; then pass "$1" "exit $code"; else fail "$1" "wanted exit $2, measured $code: $(tail -n 3 "$out/$run_name.out" | tr '\n' ' ')"; shows "$out/$run_name.out"; fi
}
# waits STEP SECONDS COMMAND...: within SECONDS of the clock the command
# succeeds, tried every two seconds, each try for at most 60; what it
# printed last is the measure.
wait_container=
waits() {
	wait_name=$1
	wait_seconds=$2
	shift 2
	started=$(date +%s)
	while :; do
		if timeout -k 2 60 "$@" > "$out/$wait_name.out" 2>&1 < /dev/null; then
			pass "$wait_name" "after $(($(date +%s) - started)) s: $(tail -n 1 "$out/$wait_name.out")"
			return 0
		fi
		if [ $(($(date +%s) - started)) -ge "$wait_seconds" ]; then break; fi
		if [ -n "$wait_container" ] && [ "$(timeout -k 2 60 podman inspect --format '{{.State.Running}}' "$wait_container" 2>&1)" != true ]; then
			fail "$wait_name" "$wait_container ended after $(($(date +%s) - started)) s: $(tail -n 2 "$out/$wait_name.out" | tr '\n' ' ')"
			shows "$out/$wait_name.out"
			return 1
		fi
		sleep 2
	done
	fail "$wait_name" "not within $wait_seconds s: $(tail -n 2 "$out/$wait_name.out" | tr '\n' ' ')"
	shows "$out/$wait_name.out"
	return 1
}
# waits_on CONTAINER STEP SECONDS COMMAND...: waits, which stops at once
# when CONTAINER has ended, as nothing it waits for can come then.
waits_on() {
	wait_container=$1
	shift
	waits "$@"
	wait_status=$?
	wait_container=
	return $wait_status
}
# finish: the last line, which the test reads.
finish() {
	if [ "$failed" -eq 0 ]; then
		echo "$case: every step passed"
		log "every step passed"
	else
		echo "$case: $failed steps failed:$failures" | fold -w 56 | head -n 4
		log "$failed steps failed:$failures"
	fi
}
"#;

/// The steps of this case: each line runs Podman as the person and says
/// what it measured.
pub(super) const SCRIPT: &str = r#"# Podman reads its first settings and makes its storage at its first run.
seconds=300
run info-runtime podman info --format '{{.Host.OCIRuntime.Name}} {{.Host.OCIRuntime.Path}}'
check info-runtime '^hull /system/commands/hull$' "$out/info-runtime.out"
run info-monitor podman info --format '{{.Host.Conmon.Path}}'
check info-monitor '^/system/commands/hull-monitor$' "$out/info-monitor.out"
run info-network podman info --format '{{.Host.NetworkBackend}} {{.Host.NetworkBackendInfo.Path}}'
check info-network '^netavark /system/commands/hull-network$' "$out/info-network.out"
run info-driver podman info --format '{{.Store.GraphDriverName}}'
check info-driver '^btrfs$' "$out/info-driver.out"
run info-mappings podman info --format '{{range .Host.IDMappings.UIDMap}}{{.ContainerID}}:{{.HostID}}:{{.Size}} {{end}}'
check info-mappings "^0:$own:1 1:100000:65536" "$out/info-mappings.out"

# The images load from their archives, under their full names.
seconds=300
run load-busybox podman load -i "$disk/busybox.tar"
check load-busybox "^Loaded image: $busybox\$" "$out/load-busybox.out"
run load-alpine podman load -i "$disk/alpine.tar"
check load-alpine "^Loaded image: $alpine\$" "$out/load-alpine.out"
run images podman images --format '{{.Repository}}:{{.Tag}}'
check images-busybox "^$busybox\$" "$out/images.out"
check images-alpine "^$alpine\$" "$out/images.out"

# One-off containers: the image's files, the user, the environment, the
# working folder and the exit status.
seconds=180
run os-release podman run --rm $alpine cat /etc/os-release
check os-release '^VERSION_ID=3\.24\.4$' "$out/os-release.out"
run user podman run --rm --user 33 $alpine id -u
check user '^33$' "$out/user.out"
run env podman run --rm -e GREETING=from-dukovo $alpine sh -c 'echo "env: $GREETING"'
check env '^env: from-dukovo$' "$out/env.out"
run workdir podman run --rm -w /usr/share $alpine pwd
check workdir '^/usr/share$' "$out/workdir.out"
# /dev/shm is the container's IPC filesystem, which System V shared memory
# needs, not a plain folder.
run shm podman run --rm $busybox grep ' /dev/shm ' /proc/mounts
check shm '^shm /dev/shm tmpfs ' "$out/shm.out"
# It holds what --shm-size says and no more.
run shm-size podman run --rm --shm-size 1m $busybox sh -c 'head -c 2000000 /dev/zero > /dev/shm/big; wc -c < /dev/shm/big'
check shm-size '^1048576$' "$out/shm-size.out"
run exit3 podman run --rm $alpine sh -c 'exit 3'
exits exit3 3

# A detached container: ps, logs, logs -f, exec, top, stats, stop and rm.
seconds=180
run detach podman run -d --name web1 $alpine sh -c 'echo started-web1; i=0; while :; do echo tick-$i; i=$((i + 1)); sleep 1; done'
check detach-id '^[0-9a-f]{64}$' "$out/detach.out"
waits ps 60 sh -c "podman ps --format '{{.Names}} {{.Status}}' | grep -E '^web1 Up'"
waits logs 60 sh -c "podman logs web1 | grep -x started-web1"
run before podman logs web1
exits before 0
before=$(grep '^tick-' "$out/before.out" | tail -n 1 | sed 's/^tick-//')
matches before-tick '^[0-9]+$' "$before"
seconds=15
run follow podman logs -f web1
exits follow 124
last=$(grep '^tick-' "$out/follow.out" | tail -n 1 | sed 's/^tick-//')
atleast follow-ticks "$((before + 1))" "$last"
seconds=120
run exec podman exec web1 cat /etc/os-release
check exec '^ID=alpine$' "$out/exec.out"
run top podman top web1
check top ' sh -c|sleep' "$out/top.out"
run stats podman stats --no-stream --format '{{.MemUsage}}' web1
exits stats 0
memory=$(sed -n 1p "$out/stats.out")
if printf '%s\n' "$memory" | grep -Eq '^[0-9.]*[1-9][0-9.]* ?[kKMG]?i?B '; then
	pass stats-memory "$memory"
else
	fail stats-memory "memory in use is '$memory', not above 0"
fi
# Its process, a shell, ignores the stop's signal, so Podman looks for five
# seconds whether it is still there, which is no error.
run stop podman stop -t 5 web1
exits stop 0
lacks stop-quiet 'Pinging|level=error' "$out/stop.out"
run rm podman rm web1
exits rm 0
run ps-after podman ps -a --format '{{.Names}}'
exits ps-after 0
equals removed "" "$(grep -x web1 "$out/ps-after.out")"

# A folder of hers at /data: the container's root gives the file the owner
# 33, and outside it is hers (ADR 0639).
mkdir -p "$HOME/data"
rm -f "$HOME/data/f"
run bind podman run --rm -v "$HOME/data:/data" $alpine sh -c 'echo from-container > /data/f && chown 33:33 /data/f && stat -c "%u:%g" /data/f'
check bind-inside '^33:33$' "$out/bind.out"
equals bind-outside "$own" "$(stat -c %u "$HOME/data/f" 2> /dev/null)"
equals bind-content from-container "$(cat "$HOME/data/f" 2> /dev/null)"

# A named volume outlives the container that wrote it.
run volume-write podman run --rm -v vol1:/v $alpine sh -c 'echo kept > /v/f'
exits volume-write 0
run volume-read podman run --rm -v vol1:/v $alpine cat /v/f
check volume-read '^kept$' "$out/volume-read.out"
run volume-list podman volume ls --format '{{.Name}}'
check volume-listed '^vol1$' "$out/volume-list.out"
run volume-rm podman volume rm vol1
exits volume-rm 0

# A published port: busybox's httpd answers at the machine's 8080.
seconds=180
run publish podman run -d --name pub1 -p 8080:80 $busybox sh -c 'mkdir -p /www && echo published-ok > /www/index.html && exec httpd -f -p 80 -h /www'
exits publish 0
waits publish-fetch 90 curl -s -m 5 http://127.0.0.1:8080/index.html
check publish-answer '^published-ok$' "$out/publish-fetch.out"
run publish-rm podman rm -f pub1
exits publish-rm 0

# A network of her own: names and aliases resolve for the containers on it
# and not for one on default.
seconds=180
run net-create podman network create net1
exits net-create 0
run net-list podman network ls --format '{{.Name}}'
check net-listed '^net1$' "$out/net-list.out"
run n1 podman run -d --name n1 --network net1 --network-alias n1alias $busybox sh -c 'mkdir -p /www && echo from-n1 > /www/index.html && exec httpd -f -p 8080 -h /www'
exits n1 0
run n2 podman run -d --name n2 --network net1 $busybox sleep 3600
exits n2 0
ip1=$(timeout -k 2 60 podman inspect n1 --format '{{(index .NetworkSettings.Networks "net1").IPAddress}}' 2>&1)
matches n1-address '^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$' "$ip1"
# BusyBox's ping opens a raw socket only, which needs CAP_NET_RAW, not in
# Podman's default set on Linux either; its wget reaches n1's httpd.
waits_on n1 reach-name 60 podman exec n2 wget -q -T 5 -O - http://n1:8080/
check reach-name '^from-n1$' "$out/reach-name.out"
waits_on n1 reach-alias 60 podman exec n2 wget -q -T 5 -O - http://n1alias:8080/
check reach-alias '^from-n1$' "$out/reach-alias.out"
run lookup-name podman exec n2 nslookup n1
check lookup-name "Address.*$ip1" "$out/lookup-name.out"
run lookup-alias podman exec n2 nslookup n1alias
check lookup-alias "Address.*$ip1" "$out/lookup-alias.out"
run isolated podman run --rm $busybox nslookup n1
if [ "$code" != 0 ] && grep -F -e "can't find n1" "$out/isolated.out" > /dev/null && ! grep -F -e "$ip1" "$out/isolated.out" > /dev/null; then
	pass isolated "exit $code: $(grep -F -e "can't find n1" "$out/isolated.out" | head -n 1)"
else
	fail isolated "a container on default did not fail with nslookup's \"can't find n1\", or found n1 (exit $code): $(tail -n 3 "$out/isolated.out" | tr '\n' ' ')"
fi
run net-clean podman rm -f n1 n2
exits net-clean 0
run net-rm podman network rm net1
exits net-rm 0

# An internal network: its name server has no name for one it does not
# hold, and a container on it alone runs without the ports it asks for,
# which it has for as long as it is on another network too.
run int-create podman network create --internal int1
exits int-create 0
run int-outside podman run --rm --network int1 $busybox nslookup example.com
check int-outside 'NXDOMAIN' "$out/int-outside.out"
run int-port podman run -d --name int-port --network int1 -p 8081:80 $busybox sh -c 'mkdir -p /www && echo int-ok > /www/index.html && exec httpd -f -p 80 -h /www'
exits int-port 0
waits_on int-port int-port-serves 60 podman exec int-port wget -q -T 5 -O - http://127.0.0.1/
# 7 is curl's status for a connection that is refused.
run int-port-closed curl -s -m 5 http://127.0.0.1:8081/index.html
exits int-port-closed 7
run open-create podman network create open1
exits open-create 0
run int-connect podman network connect open1 int-port
exits int-connect 0
waits int-port-open 60 curl -s -m 5 http://127.0.0.1:8081/index.html
check int-port-answer '^int-ok$' "$out/int-port-open.out"
run int-disconnect podman network disconnect open1 int-port
exits int-disconnect 0
run int-port-again curl -s -m 5 http://127.0.0.1:8081/index.html
exits int-port-again 7
run int-port-rm podman rm -f int-port
exits int-port-rm 0
run int-rm podman network rm -f int1 open1
exits int-rm 0

# Limits: the cgroup's files say them, and the hogs are refused, that of
# the container's own memory filesystem too.
seconds=300
run memory-max podman run --rm --memory 64m $busybox cat /sys/fs/cgroup/memory.max
check memory-max '^67108864$' "$out/memory-max.out"
run hog podman run --name hog --memory 64m $busybox sh -c 'head -c 100000000 /dev/zero | sort > /dev/null; echo hog-status $?'
run shm-hog podman run --name shm-hog --memory 64m --shm-size 256m $busybox sh -c 'head -c 100000000 /dev/zero > /dev/shm/big; echo hog-status $?'
for name in hog shm-hog; do
	state=$(timeout -k 2 60 podman inspect $name --format '{{.State.OOMKilled}} {{.State.ExitCode}}' 2>&1)
	said=$(grep '^hog-status' "$out/$name.out")
	case "$said $state" in
	"hog-status "[1-9]*" false 0" | *" true "[0-9]*) pass $name "$said OOMKilled and exit code: $state" ;;
	*) fail $name "100 MB in 64m was not stopped ('$said', OOMKilled and exit code: $state)" ;;
	esac
	run $name-rm podman rm -f $name
done
# An end at the memory limit by SIGKILL is one Podman calls out of memory.
run oom podman run --name oom --memory 64m $busybox tail /dev/zero
state=$(timeout -k 2 60 podman inspect oom --format '{{.State.OOMKilled}} {{.State.ExitCode}}' 2>&1)
case "$state" in
"true 137") pass oom "$state" ;;
"false 137") fail oom "OOMKilled and exit code do not agree: $state" ;;
"false "[1-9]*) pass oom "the limit refused memory and tail ended itself: $state" ;;
*) fail oom "tail did not run into its limit: $state" ;;
esac
run oom-rm podman rm -f oom
run pids-max podman run --rm --pids-limit 16 $busybox cat /sys/fs/cgroup/pids.max
check pids-max '^16$' "$out/pids-max.out"
# A shell ends at the first fork the limit refuses, on Linux too, so the
# forks are an inner shell's, and the outer one counts with builtins only.
run pids-forks podman run --rm --pids-limit 16 $busybox sh -c 'sh -c "i=0; while [ \$i -lt 40 ]; do sleep 20 & i=\$((i + 1)); done" 2> /dev/null; n=0; for p in /proc/[0-9]*; do n=$((n + 1)); done; echo processes $n'
processes=$(sed -n 's/^processes //p' "$out/pids-forks.out")
atmost pids-forks 16 "$processes"
atleast pids-forks-made 12 "$processes"

# podman build of a Containerfile with a RUN and a COPY, then run.
seconds=900
run build podman build -t built1 -f "$disk/build/Containerfile" "$disk/build"
exits build 0
seconds=180
run built-run podman run --rm localhost/built1:latest
check built-run '^hi$' "$out/built-run.out"
check built-copy '^greeting from the build context$' "$out/built-run.out"
# What the build wrote and copied is root's in the image, as the records
# of the build's container keep it.
run built-owners podman run --rm localhost/built1:latest stat -c '%n %u:%g %a' /x /greeting.txt
check built-owner-run '^/x 0:0 644$' "$out/built-owners.out"
check built-owner-copy '^/greeting\.txt 0:0 [0-7]+$' "$out/built-owners.out"

# commit keeps a file the container made.
run commit-make podman run --name cm1 $alpine sh -c 'echo committed > /c.txt'
exits commit-make 0
run commit-diff podman diff cm1
check commit-diff '^A /c\.txt$' "$out/commit-diff.out"
run commit podman commit cm1 committed1
exits commit 0
run commit-run podman run --rm localhost/committed1:latest sh -c 'cat /c.txt; stat -c "%n %u:%g %a" /c.txt'
check commit-run '^committed$' "$out/commit-run.out"
check commit-owner '^/c\.txt 0:0 644$' "$out/commit-run.out"
run commit-rm podman rm -f cm1
exits commit-rm 0

# docker is podman.
run docker-run docker run --rm $alpine true
exits docker-run 0
run docker-ps docker ps -a
check docker-ps '^CONTAINER ID ' "$out/docker-ps.out"
# Podman names itself by the name it runs by, as with a link on Linux.
run docker-version docker --version
check docker-version '^docker version 6\.2\.1$' "$out/docker-version.out"

# A restart policy: on-failure:2 runs the failing command three times.
seconds=180
run restart podman run -d --name rp1 --restart on-failure:2 $busybox sh -c 'echo attempt; exit 3'
exits restart 0
waits restart-count 240 sh -c "podman inspect rp1 --format '{{.RestartCount}} {{.State.Status}} {{.State.ExitCode}}' | grep -x '2 exited 3'"
equals restart-attempts 3 "$(timeout -k 2 60 podman logs rp1 2>&1 | grep -c '^attempt$')"
run restart-rm podman rm -f rp1
exits restart-rm 0

# Health checks run on the monitor's timer (ADR 0636): the startup check
# passes and hands over to the regular check, which says healthy, and
# says unhealthy once what it tests is gone.
seconds=180
run health podman run -d --name hc1 --health-startup-cmd 'touch /tmp/ok' --health-startup-interval 1s --health-cmd 'test -e /tmp/ok' --health-interval 2s --health-retries 1 $busybox sleep 3600
exits health 0
waits_on hc1 healthy 120 sh -c "podman inspect hc1 --format '{{.State.Health.Status}}' | grep -x healthy"
run health-break podman exec hc1 rm /tmp/ok
exits health-break 0
waits_on hc1 unhealthy 120 sh -c "podman inspect hc1 --format '{{.State.Health.Status}}' | grep -x unhealthy"
run health-rm podman rm -f hc1
exits health-rm 0

# save and load round trip, last: it removes busybox for a moment.
seconds=300
run save podman save -o "$HOME/busybox-saved.tar" $busybox
exits save 0
run rmi podman rmi $busybox
exits rmi 0
run reload podman load -i "$HOME/busybox-saved.tar"
check reload "^Loaded image: $busybox\$" "$out/reload.out"
run reloaded podman run --rm $busybox echo round-trip
check reloaded '^round-trip$' "$out/reloaded.out"
rm -f "$HOME/busybox-saved.tar"

# podman top on an image with no ps in it (Debian's base): the default
# columns with %CPU, the numbers of the container by descriptors, and a
# ps(1) option that is not a descriptor, which the image's own ps would
# run, where alpine's busybox has one.
run load-debian podman load -i "$disk/debian.tar"
check load-debian "^Loaded image: $debian\$" "$out/load-debian.out"
run top-debian-start podman run -d --name tops $debian sleep 600
exits top-debian-start 0
run top-default podman top tops
check top-default-columns '^USER +PID +PPID +%CPU +ELAPSED +TTY +TIME +COMMAND' "$out/top-default.out"
check top-default-sleep 'sleep 600' "$out/top-default.out"
run top-fields podman top tops pid ppid capeff seccomp
check top-fields-header '^PID +PPID +EFFECTIVE CAPS +SECCOMP' "$out/top-fields.out"
check top-fields-row '^1 +0 +([A-Z_]+,)*CHOWN(,[A-Z_]+)* +filter' "$out/top-fields.out"
run top-alpine-start podman run -d --name topa $alpine sleep 600
exits top-alpine-start 0
run top-ef podman top topa -ef
check top-ef-runs-ps 'sleep 600' "$out/top-ef.out"
run top-clean podman rm -f tops topa
"#;

/// A Containerfile of two steps and a copy, which the build step runs from
/// its own folder of the disk.
pub(super) const CONTAINERFILE: &str = "FROM docker.io/library/alpine:3.24.4
RUN echo hi > /x
COPY greeting.txt /greeting.txt
CMD [\"sh\", \"-c\", \"cat /x /greeting.txt\"]
";

/// The file the Containerfile copies.
pub(super) const GREETING: &str = "greeting from the build context\n";

/// The script of case `name` from its `body`: its name, the full names of
/// the fixture images as shell variables, the checks and the steps.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn script(name: &str, body: &str) -> Result<String, String> {
    let mut text = format!("#!/bin/sh\ncase={name}\n");
    for (image, fixture) in container_fixtures::fixtures()? {
        text.push_str(&format!("{image}={}\n", fixture.reference()));
    }
    Ok(format!("{text}{PRELUDE}{body}finish\n"))
}

/// Makes the disk of bundles: Podman's and Compose's `.dkv` files.
pub fn make_bundles_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        BUNDLE_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
    })
}

/// Makes the disk of archives: each fixture image as `NAME.tar`, the two
/// OSV exports, and the scripts and files of the four cases in a folder of
/// their own each where they need one.
pub fn make_archives_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let staged = ctx.target.join("containers-podman").join("disk");
    if staged.exists() {
        std::fs::remove_dir_all(&staged)
            .map_err(|err| format!("clearing {}: {err}", staged.display()))?;
    }
    let folder = |name: &str| -> Result<PathBuf, String> {
        let folder = staged.join(name);
        std::fs::create_dir_all(&folder)
            .map_err(|err| format!("making {}: {err}", folder.display()))?;
        Ok(folder)
    };
    let (build, compose) = (folder("build")?, folder("compose")?);
    let tiny = folder("compose/tiny")?;
    let root = &staged;
    let write = |at: &Path, text: &str| -> Result<(), String> {
        std::fs::write(at, text).map_err(|err| format!("writing {}: {err}", at.display()))
    };
    for (file, text) in [
        ("run-podman.sh", script("containers-podman", SCRIPT)?),
        ("run-images.sh", script("containers-images", super::containers_images::SCRIPT)?),
        ("run-compose.sh", script("containers-compose", super::containers_compose::SCRIPT)?),
        (
            "run-service-early.sh",
            script("containers-service-early", super::containers_service::EARLY_SCRIPT)?,
        ),
        ("run-service.sh", script("containers-service", super::containers_service::SCRIPT)?),
    ] {
        write(&root.join(file), &text)?;
    }
    write(&root.join(super::containers_service::SERVICE_FILE), &super::containers_service::service()?)?;
    write(&root.join(super::containers_service::BAD_SERVICE_FILE), &super::containers_service::bad_service()?)?;
    write(
        &root.join(super::containers_service::ACCOUNT_SERVICE_FILE),
        &super::containers_service::account_service()?,
    )?;
    super::containers_cpu::stage(ctx, root)?;
    super::containers_pause::stage(ctx, root)?;
    super::containers_checkpoint::stage(ctx, root)?;
    super::containers_cli::stage(root)?;
    super::containers_devbox::stage(root)?;
    super::containers_lan::stage(root)?;
    super::containers_network::stage_podman(root)?;
    write(&build.join("Containerfile"), CONTAINERFILE)?;
    write(&build.join("greeting.txt"), GREETING)?;
    write(&compose.join("compose.yaml"), &super::containers_compose::compose_file()?)?;
    write(&tiny.join("Dockerfile"), &super::containers_compose::tiny_dockerfile()?)?;
    let cache = ctx.target.join("containers-podman").join("archives");
    let mut archives = Vec::new();
    for (name, fixture) in container_fixtures::fixtures()? {
        if name == "busybox" {
            // The layout Hull's steps unpack the layer of.
            container_fixtures::write_layout(ctx, &name, &fixture, &root.join("busybox-layout"))
                .map_err(|err| err.to_string())?;
        }
        let file = container_fixtures::cached_archive(ctx, &name, &fixture, &cache)
            .map_err(|err| err.to_string())?;
        archives.push((file, format!("{name}.tar")));
    }
    for (name, zip) in container_fixtures::osv_exports().map_err(|err| err.to_string())? {
        std::fs::write(root.join(name), zip).map_err(|err| format!("writing {name}: {err}"))?;
    }
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "50444d41", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&staged)
        .map_err(|err| format!("reading {}: {err}", staged.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    host_tool(std::process::Command::new("mcopy").args(["-s", "-i", &image]).args(&entries).arg("::/"))?;
    for (file, name) in &archives {
        host_tool(
            std::process::Command::new("mcopy")
                .args(["-i", &image])
                .arg(file)
                .arg(format!("::/{name}")),
        )?;
    }
    Ok(())
}

/// Boots to alice's shell with the root grown to 3 GiB and both disks
/// mounted, as `go-toolchain` does for its bundle's room, and elevate
/// unlocked.
pub(in crate::test) fn ready(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    ready_at(vm, BUNDLES, ARCHIVES)
}

/// What [`ready`] does after the sign-in, for a case that has its disk of
/// bundles at `bundles` and its disk of archives at `archives`, as a case
/// with a disk of its own before them has.
pub(in crate::test) fn ready_at(vm: &mut Vm, bundles: &str, archives: &str) -> Result<(), String> {
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    for volume in [bundles, archives] {
        let disk = volume.trim_start_matches("/volumes/");
        vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of {disk} at {volume}"))?;
    }
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 3 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])
}

/// Installs the bundle `file` of the disk of bundles, for alice, or for
/// everyone through elevate, and waits for its end.
pub(in crate::test) fn install(vm: &mut Vm, file: &str, for_everyone: bool) -> Result<(), String> {
    install_at(vm, BUNDLES, file, for_everyone)
}

/// [`install`] for a disk of bundles mounted at `bundles`.
pub(in crate::test) fn install_at(
    vm: &mut Vm,
    bundles: &str,
    file: &str,
    for_everyone: bool,
) -> Result<(), String> {
    let elevate = if for_everyone { "elevate " } else { "" };
    let everyone = if for_everyone { "--for-everyone " } else { "" };
    run_within(
        vm,
        &format!("clear; {elevate}bundle install {everyone}--yes {bundles}/{file}; echo \"install $?\""),
        900,
    )?;
    vm.expect_screen(&["install 0"])
}

/// Runs `command`, a command of a bundle, once with its answer to the
/// question the first run of such a command asks, until `needle` shows.
pub(in crate::test) fn first_run(vm: &mut Vm, command: &str, needle: &str) -> Result<(), String> {
    run_answering_until(vm, &format!("clear; {command}"), needle, FIRST_RUN_SECONDS)
}

/// Runs `script` from the disk of archives and checks that every step of
/// `test` passed, with the lines of those that did not.
pub(super) fn run_script(vm: &mut Vm, script: &str, test: &str, seconds: u64) -> Result<(), String> {
    run_script_at(vm, ARCHIVES, script, test, seconds)
}

/// [`run_script`] for a disk of archives mounted at `archives`; `script`
/// may be followed by the arguments the script takes.
pub(super) fn run_script_at(
    vm: &mut Vm,
    archives: &str,
    script: &str,
    test: &str,
    seconds: u64,
) -> Result<(), String> {
    run_within(vm, &format!("clear; sh {archives}/{script}"), seconds)?;
    let screen = vm.screen()?;
    if screen.iter().any(|line| line.trim() == format!("{test}: every step passed")) {
        return Ok(());
    }
    let failed: Vec<&str> = screen
        .iter()
        .map(|line| line.trim())
        .filter(|line| line.starts_with(&format!("{test}: ")))
        .collect();
    Err(format!("{test}: not every step passed: {}", failed.join("; ")))
}

/// Powers the machine off with its button and waits for its end.
pub(super) fn power_off(vm: &mut Vm) -> Result<(), String> {
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// What the terminal step types: a container with a terminal that says a
/// sum's result, reads a line and says it, then opens /dev/tty, which only a
/// process whose session has the terminal can. The text it prints is not in the
/// command line (`ready-$((40+2))` prints `ready-42`, `echo "pty:" yes`
/// prints `pty: yes`), so the echo of what was typed cannot be taken for it.
const TERMINAL_COMMAND: &str = "clear; podman run -it --rm docker.io/library/alpine:3.24.4 sh -c \
     'echo ready-$((40+2)); read line; echo \"heard: $line\"; test -t 0 && echo \"pty:\" yes; \
     : < /dev/tty && echo \"session:\" yes'";

/// How long the terminal step waits for each thing it expects, in seconds.
const TERMINAL_SECONDS: u64 = 120;

/// Waits up to `seconds` until the screen shows each of `needles`.
fn expect_screen_within(vm: &mut Vm, needles: &[&str], seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let screen = vm.screen()?;
        match screen_shows(&screen, needles) {
            Ok(()) => return Ok(()),
            Err(err) if Instant::now() >= deadline => return Err(err),
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

/// `podman run -it` in her pane: the container's input is the terminal's,
/// so what she types is echoed by the pty and read by the container.
fn terminal_echoes(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", TERMINAL_COMMAND)?;
    expect_screen_within(vm, &["ready-42"], TERMINAL_SECONDS)?;
    vm.type_text("through a pty\n")?;
    expect_screen_within(vm, &["heard: through a pty", "pty: yes", "session: yes"], TERMINAL_SECONDS)
}

fn containers_podman(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, false)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    // docker is Podman under another name and prints its version as
    // `docker version 6.2.1`, which the step before's line nearly is, left on
    // the screen until `clear` runs: the sum's result is text only this step
    // prints.
    first_run(vm, "docker --version; echo docker-ran-$((40+2))", "docker-ran-42")?;
    run_script(vm, "run-podman.sh", "containers-podman", RUN_SECONDS)?;
    terminal_echoes(vm)?;
    power_off(vm)
}

/// The lines of `script` that call podman, docker or hull outside `run`
/// and `waits`, or inside a `$(...)`, without `timeout` before the call.
#[cfg(test)]
pub(super) fn unbounded_calls(script: &str) -> Vec<String> {
    let helpers = ["run ", "waits ", "waits_on ", "check ", "lacks ", "matches ", "equals ", "exits "];
    let calls = |text: &str| ["podman ", "docker ", "hull "].iter().any(|call| text.contains(call));
    script
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter(|line| {
            let outside = !helpers.iter().any(|helper| line.starts_with(helper));
            let substituted = line.split("$(").skip(1).any(|part| {
                let command = part.split(')').next().unwrap_or("");
                calls(command) && !command.contains("timeout -k 2 ")
            });
            (outside && calls(line) && !line.contains("timeout -k 2 ")) || substituted
        })
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_files_are_named_for_the_recipes_versions() {
        let podman = include_str!("../../../../../ports/podman/recipe.toml");
        let compose = include_str!("../../../../../ports/docker-compose/recipe.toml");
        assert!(podman.contains("version = \"6.2.1\"") && PODMAN_FILE.contains("-6.2.1."));
        assert!(compose.contains("version = \"5.8.1\"") && COMPOSE_FILE.contains("-5.8.1."));
        for (file, prefix) in [PODMAN_FILE, COMPOSE_FILE].iter().zip(BUNDLE_PREFIXES) {
            assert!(file.starts_with(prefix), "{file}");
        }
    }

    #[test]
    fn the_top_columns_are_the_ones_runtimetop_names() {
        let top = include_str!("../../../../../ports/podman/patches/0002-libpod-for-radix.patch");
        assert!(top.contains(r#"{"", "capeff", "EFFECTIVE CAPS", "#));
        assert!(top.contains(r#""user", "pid", "ppid", "pcpu", "etime", "tty", "time", "args""#));
        assert!(top.contains(r#"return "filter""#));
        assert!(SCRIPT.contains("'^PID +PPID +EFFECTIVE CAPS +SECCOMP'"));
    }

    #[test]
    fn a_script_names_the_images_and_ends_with_its_finish() {
        let text = script("containers-podman", SCRIPT).unwrap();
        assert!(text.starts_with("#!/bin/sh\ncase=containers-podman\n"));
        for (name, reference) in [
            ("alpine", "docker.io/library/alpine:3.24.4"),
            ("busybox", "docker.io/library/busybox:1.38.0"),
            ("nginx", "docker.io/library/nginx:1.30.8-alpine"),
            ("postgres", "docker.io/library/postgres:19.0-alpine3.24"),
        ] {
            assert!(text.contains(&format!("\n{name}={reference}\n")), "{name}");
        }
        assert!(text.ends_with("\nfinish\n"));
        // The line the test reads to say every step passed.
        assert!(PRELUDE.contains("echo \"$case: every step passed\""));
    }

    #[test]
    fn the_containerfile_builds_from_the_alpine_fixture_and_copies_its_file() {
        let fixtures = container_fixtures::fixtures().unwrap();
        let alpine = fixtures["alpine"].reference();
        assert!(CONTAINERFILE.starts_with(&format!("FROM {alpine}\n")));
        assert!(CONTAINERFILE.contains("COPY greeting.txt /greeting.txt"));
        assert!(SCRIPT.contains("^greeting from the build context$"));
        assert_eq!(GREETING, "greeting from the build context\n");
        assert!(TERMINAL_COMMAND.contains(&alpine));
    }

    #[test]
    fn each_wait_is_bounded_and_each_run_has_its_limit() {
        // Every command of the script runs under `run` or `waits`, which
        // end it by `timeout`, and the loops of the prelude count to a limit.
        assert!(PRELUDE.contains("timeout -k 2 \"$seconds\""));
        assert!(PRELUDE.contains("timeout -k 2 60"));
        assert!(PRELUDE.contains("-ge \"$wait_seconds\" ]"));
        assert!(PRELUDE.contains("started=$(date +%s)"));
        // A wait names its seconds, and the script has no loop of its own but
        // the containers'.
        assert!(!SCRIPT.contains("while true") && !SCRIPT.contains("until "));
        for wait in SCRIPT.lines().filter(|line| line.starts_with("waits ")) {
            let seconds: u64 = wait.split(' ').nth(2).unwrap().parse().unwrap();
            assert!((1..=240).contains(&seconds), "{wait}");
        }
        const { assert!(RUN_SECONDS < 3600) };
    }

    #[test]
    fn every_call_of_a_script_is_bounded_by_timeout() {
        for (name, script) in [
            ("podman", SCRIPT),
            ("images", super::super::containers_images::SCRIPT),
            ("compose", super::super::containers_compose::SCRIPT),
        ] {
            assert_eq!(unbounded_calls(script), Vec::<String>::new(), "{name}");
        }
        // The check catches a call that has no `timeout`.
        let found = unbounded_calls("ip=$(podman inspect n1)\nrun x podman ps\nstate=$(timeout -k 2 60 podman ps)\n");
        assert_eq!(found, ["ip=$(podman inspect n1)"]);
        assert_eq!(unbounded_calls("podman rm -f a\n"), ["podman rm -f a"]);
    }

    #[test]
    fn the_disks_are_the_root_the_bundles_and_the_archives() {
        assert_eq!(DISKS.len(), 3);
        assert_eq!(DISKS[1].fat, PODMAN_FILES);
        assert_eq!(DISKS[2].fat, CONTAINER_ARCHIVES);
        assert_ne!(PODMAN_FILES, CONTAINER_ARCHIVES);
        assert_eq!(BUNDLES, "/volumes/vdb");
        assert_eq!(ARCHIVES, "/volumes/vdc");
    }
}
