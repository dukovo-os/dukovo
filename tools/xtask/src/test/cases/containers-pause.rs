// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container is paused and resumed (Phase 18 step 7b, ADR 0941): every
//! process of it waits on its way back to user mode, and no call of a process
//! ends with an error for it. The disks and the Hull steps are those of the
//! case containers-cpu, on busybox's layer, with three static programs of this
//! case: one that counts the calls that end with EINTR, one that reads a
//! FIFO and says when it read each line, and one that waits for its child
//! with `WUNTRACED` and says what it sees.
//!
//! A container that counts to a log every 10 ms stops counting when paused,
//! its state says paused, and it counts again within 100 ms of the
//! resume. A program that sleeps, polls and reads in a loop and counts the
//! EINTR it gets counts none across a pause. A program blocked in a read of a
//! FIFO that is written while the container is paused does not say it for half
//! a second, and says it within 100 ms of the resume. `hull kill KILL` ends a
//! paused container within a second, and `hull delete --force` removes one;
//! a TERM sent to a paused container runs its handler after the resume. A
//! container that forks as fast as it can is paused within a second and has
//! the same processes for two seconds, and one of 64 busy threads is paused
//! within 200 ms. A quota and a pause together give the quota's share of
//! the CPU afterwards. A child that is stopped by SIGSTOP stays stopped
//! while its container is paused though it is sent SIGCONT, and runs after the
//! resume; `hull exec` in a paused container is refused with "the container is
//! paused"; a parent that waits for a child with WUNTRACED sees nothing of a
//! pause. In the container, `cgroup.freeze` says 0 and `cgroup.events` says
//! the line `frozen 0`. Podman's pause shows in `podman ps -a` as Paused (a
//! plain `podman ps` lists running containers alone), `podman
//! stats` answers for a paused container, and `podman unpause` and `podman
//! top` work.
//!
//! Every wait is bounded and every command runs under `timeout`. Each check
//! says what it measured on the serial log. Run the case with `--timeout
//! 1200`.

use super::super::*;
use super::containers_cpu::HULL_HELPERS;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 1000;

/// The test.
pub const CASE: Case = Case {
    name: "containers-pause",
    about: "A container is paused and resumed (ADR 0941): hull pause makes hull state say paused, a counter in its log stops for 2 seconds and counts again within 100 ms of hull resume; a program that sleeps, polls and reads counts no EINTR across a pause; a line written to a FIFO that a paused container reads is printed within 100 ms of the resume and not before; hull kill KILL ends a paused container within a second and hull delete --force removes another; a TERM sent while paused runs the handler after the resume; a fork storm is paused within a second with its processes unchanged, and 64 busy threads within 200 ms; a quota and a pause together keep the quota's share afterwards; SIGCONT sent to a stopped child of a paused container does nothing until the resume, hull exec is refused with the container is paused and a parent that waits for its child with WUNTRACED sees nothing of the pause; cgroup.freeze says 0 and cgroup.events frozen 0; podman pause shows Paused in podman ps -a, podman stats answers, and podman unpause and podman top work",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, as the Podman cases have it.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: containers_pause,
    disks: DISKS,
    second: None,
};

/// The program that counts EINTR: `eintr SECONDS` sleeps for 5 ms, polls a
/// pipe and reads it, in a loop, for SECONDS of the clock, with a thread that
/// writes a byte into the pipe every 5 ms, and says how many calls of the two
/// threads ended with EINTR.
const EINTR_C: &str = r#"// Counts the calls that end with EINTR.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

static int pipe_ends[2];
static atomic_long interrupted;

// The monotonic clock in milliseconds.
static long now_ms(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

// Writes a byte into the pipe after each nap of 5 ms.
static void *writer(void *unused) {
	(void)unused;
	for(;;) {
		struct timespec nap = {0, 5000000};
		if(nanosleep(&nap, NULL) != 0 && errno == EINTR)
			atomic_fetch_add(&interrupted, 1);
		if(write(pipe_ends[1], "x", 1) < 0 && errno == EINTR)
			atomic_fetch_add(&interrupted, 1);
	}
	return NULL;
}

int main(int argc, char **argv) {
	if(argc < 2) {
		fprintf(stderr, "usage: eintr SECONDS\n");
		return 2;
	}
	long end = now_ms() + atol(argv[1]) * 1000;
	if(pipe(pipe_ends) != 0) {
		perror("eintr: pipe");
		return 1;
	}
	pthread_t thread;
	if(pthread_create(&thread, NULL, writer, NULL) != 0) {
		fprintf(stderr, "eintr: no thread\n");
		return 1;
	}
	long rounds = 0;
	while(now_ms() < end) {
		struct timespec nap = {0, 5000000};
		if(nanosleep(&nap, NULL) != 0 && errno == EINTR)
			atomic_fetch_add(&interrupted, 1);
		struct pollfd waiting = {pipe_ends[0], POLLIN, 0};
		if(poll(&waiting, 1, 20) < 0 && errno == EINTR)
			atomic_fetch_add(&interrupted, 1);
		char byte;
		if(read(pipe_ends[0], &byte, 1) < 0 && errno == EINTR)
			atomic_fetch_add(&interrupted, 1);
		rounds++;
	}
	printf("eintr %ld rounds %ld\n", (long)atomic_load(&interrupted), rounds);
	fflush(stdout);
	return 0;
}
"#;

/// The program that reads a FIFO: `fifo-reader PATH` opens it for reading and
/// writing, so that the open does not wait, and says each line it reads with
/// the milliseconds since the machine started, as the script's `millis` does.
const FIFO_C: &str = r#"// Says when each line of a FIFO was read.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

// The milliseconds since the machine started.
static long now_ms(void) {
	struct timespec now;
	clock_gettime(CLOCK_BOOTTIME, &now);
	return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

int main(int argc, char **argv) {
	if(argc < 2) {
		fprintf(stderr, "usage: fifo-reader PATH\n");
		return 2;
	}
	int fifo = open(argv[1], O_RDWR);
	if(fifo < 0) {
		perror("fifo-reader: open");
		return 1;
	}
	printf("fifo-reader: ready\n");
	fflush(stdout);
	char text[256];
	size_t held = 0;
	for(;;) {
		ssize_t got = read(fifo, text + held, sizeof(text) - held - 1);
		if(got <= 0)
			return 1;
		long when = now_ms();
		held += (size_t)got;
		text[held] = 0;
		char *end;
		char *line = text;
		while((end = strchr(line, '\n')) != NULL) {
			*end = 0;
			printf("line %s at %ld\n", line, when);
			line = end + 1;
		}
		fflush(stdout);
		held = strlen(line);
		memmove(text, line, held + 1);
	}
}
"#;

/// The program that waits for a child: `watch MODE` forks a child and waits
/// for it with `WUNTRACED` and `WCONTINUED`, saying what happened to it. In the
/// mode `stopped` the child stops itself with SIGSTOP and says when it is
/// continued; in the mode `quiet` it only sleeps.
const WATCH_C: &str = r#"// A parent that waits for its child with WUNTRACED.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
	if(argc < 2) {
		fprintf(stderr, "usage: watch stopped|quiet\n");
		return 2;
	}
	int stops = strcmp(argv[1], "stopped") == 0;
	pid_t child = fork();
	if(child < 0) {
		perror("watch: fork");
		return 1;
	}
	if(child == 0) {
		if(stops) {
			printf("child: stopping\n");
			fflush(stdout);
			raise(SIGSTOP);
			printf("child: continued\n");
			fflush(stdout);
		}
		for(;;)
			sleep(1);
	}
	printf("parent: ready\n");
	fflush(stdout);
	for(;;) {
		int status;
		if(waitpid(child, &status, WUNTRACED | WCONTINUED) < 0)
			return 1;
		if(WIFSTOPPED(status))
			printf("parent: stopped\n");
		else if(WIFCONTINUED(status))
			printf("parent: continued\n");
		else
			printf("parent: ended\n");
		fflush(stdout);
		if(!WIFSTOPPED(status) && !WIFCONTINUED(status))
			return 0;
	}
}
"#;

/// What the containers' `sh` runs, from the disk.
const TICKER: &str = "i=0
while :; do
	echo \"tick-$i\"
	i=$((i + 1))
	sleep 0.01
done
";
const HANDLER: &str = "trap 'echo handled-term' TERM
echo handler-ready
while :; do
	sleep 0.1
done
";
const STORM: &str = "echo storm-ready
while :; do
	/bin/true
done
";

/// The steps of this case.
const SCRIPT: &str = r#"seconds=120
unpack
# lines NAME: the lines the container has written to its log.
lines() {
	echo $(( $(wc -l < "$out/$1.log") ))
}
# count NAME: the processes of the container, as hull ps says.
count() {
	timeout -k 2 30 hull ps --format json "$1" | tr ',' '\n' | wc -l | tr -d ' '
}
# launch NAME: the container created, started and running, or a failed step.
launch() {
	up "$1"
	if running "$1"; then pass "$1-running" "state says running"; else fail "$1-running" "$(tail -n 2 "$out/$1.log" | tr '\n' ' ')"; fi
}

# 1. A counter in a log stops while its container is paused and counts again
# at once after the resume.
bundle ticker '"/probe/ticker.sh"' '' || fail ticker-bundle "no bundle"
launch ticker
sleep 2
run cgroup-freeze hull exec ticker cat /sys/fs/cgroup/cgroup.freeze
check cgroup-freeze '^0$' "$out/cgroup-freeze.out"
run cgroup-events hull exec ticker cat /sys/fs/cgroup/cgroup.events
check cgroup-events '^frozen 0$' "$out/cgroup-events.out"
atleast ticker-counts 20 "$(lines ticker)"
run pause hull pause ticker
exits pause 0
run state hull state ticker
check paused '"status": "paused"' "$out/state.out"
before=$(lines ticker)
sleep 2
equals ticker-still "$before" "$(lines ticker)"
run resume hull resume ticker
exits resume 0
sleep 0.1
atleast ticker-moves "$((before + 1))" "$(lines ticker)"
down ticker

# 2. No EINTR: the program counts the calls that end with it.
bundle eintr '"-c", "exec /probe/eintr 12"' '' || fail eintr-bundle "no bundle"
launch eintr
sleep 2
run eintr-pause hull pause eintr
exits eintr-pause 0
sleep 1
run eintr-resume hull resume eintr
exits eintr-resume 0
waits eintr-done 60 grep '^eintr ' "$out/eintr.log"
check eintr-none '^eintr 0 rounds [0-9]+$' "$out/eintr.log"
down eintr

# 3. A read of a FIFO that gets its data while its container is paused keeps
# it, and returns it after the resume and not before.
rm -rf "$HOME/fifo-dir"
mkdir -p "$HOME/fifo-dir"
run mkfifo mkfifo "$HOME/fifo-dir/f"
exits mkfifo 0
fifo_mount="{\"destination\": \"/fifo\", \"type\": \"bind\", \"source\": \"$HOME/fifo-dir\", \"options\": [\"rbind\", \"rw\"]},"
bundle fifo '"-c", "exec /probe/fifo-reader /fifo/f"' '' "$fifo_mount" || fail fifo-bundle "no bundle"
launch fifo
waits fifo-ready 30 grep -x 'fifo-reader: ready' "$out/fifo.log"
run fifo-pause hull pause fifo
exits fifo-pause 0
run fifo-write timeout -k 2 10 sh -c 'echo hello-fifo > "$1"' sh "$HOME/fifo-dir/f"
exits fifo-write 0
sleep 0.5
lacks fifo-held 'hello-fifo' "$out/fifo.log"
resumed=$(millis)
run fifo-resume hull resume fifo
exits fifo-resume 0
returned=$(millis)
waits fifo-read 30 grep 'line hello-fifo at ' "$out/fifo.log"
read_at=$(sed -n 's/^line hello-fifo at //p' "$out/fifo.log" | head -n 1)
atleast fifo-not-before "$resumed" "$read_at"
atmost fifo-within-100ms "$((returned + 100))" "$read_at"
down fifo

# 4. KILL ends a paused container within a second, and a paused one is
# deleted by force.
bundle victim '"/probe/ticker.sh"' '' || fail victim-bundle "no bundle"
bundle spare '"/probe/ticker.sh"' '' || fail spare-bundle "no bundle"
launch victim
launch spare
run kill-pause-victim hull pause victim
exits kill-pause-victim 0
run kill-pause-spare hull pause spare
exits kill-pause-spare 0
# The second counts from the return of hull kill, which has sent the
# signal by then; the time the call itself took is logged.
called=$(millis)
run kill hull kill victim KILL
exits kill 0
killed=$(millis)
log "the call to kill took $((killed - called)) ms"
ended=
tries=0
while [ $tries -lt 30 ]; do
	if timeout -k 2 30 hull state victim 2> /dev/null | grep -q '"status": "stopped"'; then ended=$(( $(millis) - killed )); break; fi
	sleep 0.1
	tries=$((tries + 1))
done
atmost kill-within-a-second 1000 "${ended:-99999}"
run delete-spare hull delete --force spare
exits delete-spare 0
down victim

# 5. A signal sent to a paused container waits for the resume.
bundle handler '"/probe/handler.sh"' '' || fail handler-bundle "no bundle"
launch handler
waits handler-ready 30 grep -x handler-ready "$out/handler.log"
run handler-pause hull pause handler
exits handler-pause 0
run handler-term hull kill handler TERM
exits handler-term 0
sleep 1
lacks handler-waits 'handled-term' "$out/handler.log"
run handler-resume hull resume handler
exits handler-resume 0
waits handler-runs 30 grep -x handled-term "$out/handler.log"
down handler

# 6. A fork storm is paused within a second, and has the same processes while
# it is.
bundle storm '"/probe/storm.sh"' '' || fail storm-bundle "no bundle"
launch storm
sleep 2
started=$(millis)
run storm-pause hull pause storm
exits storm-pause 0
atmost storm-pause-time 1000 "$(( $(millis) - started ))"
first=$(count storm)
sleep 2
equals storm-processes "$first" "$(count storm)"
run storm-resume hull resume storm
exits storm-resume 0
down storm

# 7. Sixty-four busy threads are paused within 200 ms.
bundle threads '"-c", "exec /probe/spin 64"' '' || fail threads-bundle "no bundle"
launch threads
sleep 2
started=$(millis)
run threads-pause hull pause threads
exits threads-pause 0
elapsed=$(( $(millis) - started ))
log "64 threads paused in $elapsed ms"
atmost threads-pause-time 200 "$elapsed"
run threads-resume hull resume threads
exits threads-resume 0
down threads

# 8. A quota and a pause together: the share after the resume is the quota's.
bundle limited '"-c", "while :; do :; done"' '"resources": {"cpu": {"quota": 50000, "period": 100000}},' || fail limited-bundle "no bundle"
launch limited
sleep 1
run limited-pause hull pause limited
exits limited-pause 0
sleep 1
run limited-resume hull resume limited
exits limited-resume 0
before=$(sample limited)
sleep 2
after=$(sample limited)
within limited-share 450 550 "$(usage "$before" "$after")"
down limited

# 9. Job control: SIGCONT to a stopped child of a paused container waits for
# the resume, and so does the child; hull exec is refused. The signal goes
# through hull kill --all, as the container's processes are in a session
# and domain of their own, which only its keeper may signal.
bundle jobs '"-c", "exec /probe/watch stopped"' '' || fail jobs-bundle "no bundle"
launch jobs
waits jobs-stopped 30 grep -x 'parent: stopped' "$out/jobs.log"
run jobs-pause hull pause jobs
exits jobs-pause 0
run jobs-cont hull kill --all jobs CONT
exits jobs-cont 0
sleep 1
lacks jobs-still 'child: continued' "$out/jobs.log"
run jobs-exec hull exec jobs true
refused jobs-exec "the container is paused"
run jobs-resume hull resume jobs
exits jobs-resume 0
waits jobs-runs 30 grep -x 'child: continued' "$out/jobs.log"
down jobs

# 10. The parent of a process sees nothing of a pause.
bundle quiet '"-c", "exec /probe/watch quiet"' '' || fail quiet-bundle "no bundle"
launch quiet
waits quiet-ready 30 grep -x 'parent: ready' "$out/quiet.log"
run quiet-pause hull pause quiet
exits quiet-pause 0
sleep 1
run quiet-resume hull resume quiet
exits quiet-resume 0
sleep 1
lacks quiet-sees-nothing '^parent: (stopped|continued|ended)' "$out/quiet.log"
down quiet

# 12. Podman: pause and unpause, and what is shown of a paused container.
seconds=300
run load-busybox podman load -i "$disk/busybox.tar"
check load-busybox "^Loaded image: $busybox\$" "$out/load-busybox.out"
run podman-run podman run -d --name pz1 $busybox sleep 3600
exits podman-run 0
run podman-pause podman pause pz1
exits podman-pause 0
run podman-ps podman ps -a --format '{{.Names}} {{.Status}}'
check podman-paused '^pz1 .*Paused' "$out/podman-ps.out"
run podman-stats podman stats --no-stream --format '{{.Name}}' pz1
exits podman-stats 0
run podman-unpause podman unpause pz1
exits podman-unpause 0
run podman-top podman top pz1
exits podman-top 0
check podman-top-sleep 'sleep' "$out/podman-top.out"
run podman-rm podman rm -f pz1
exits podman-rm 0
"#;

/// Writes the case's script and programs into `staged`, the folder of the
/// disk of archives.
pub(super) fn stage(ctx: &Ctx, staged: &Path) -> Result<(), String> {
    let script =
        super::containers_podman::script("containers-pause", &format!("{HULL_HELPERS}{SCRIPT}"))?;
    let file = staged.join("run-pause.sh");
    std::fs::write(&file, script).map_err(|err| format!("writing {}: {err}", file.display()))?;
    for (name, text) in [("ticker.sh", TICKER), ("handler.sh", HANDLER), ("storm.sh", STORM)] {
        let file = staged.join(name);
        std::fs::write(&file, text).map_err(|err| format!("writing {}: {err}", file.display()))?;
    }
    for (name, text) in [("eintr", EINTR_C), ("fifo-reader", FIFO_C), ("watch", WATCH_C)] {
        super::containers_runtime::build_static_c(ctx, name, text, &staged.join(name))?;
    }
    Ok(())
}

fn containers_pause(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, false)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    run_script(vm, "run-pause.sh", "containers-pause", RUN_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::super::containers_podman::unbounded_calls;
    use super::*;

    fn body() -> String {
        format!("{HULL_HELPERS}{SCRIPT}")
    }

    #[test]
    fn every_call_of_hull_and_podman_is_bounded_by_timeout() {
        assert_eq!(unbounded_calls(&body()), Vec::<String>::new());
    }

    #[test]
    fn every_loop_counts_to_a_bound_and_every_wait_names_its_seconds() {
        for line in body().lines().filter(|line| line.trim_start().starts_with("while ")) {
            assert!(line.contains("-lt ") || line == "while :; do", "{line}");
        }
        for wait in SCRIPT.lines().filter(|line| line.starts_with("waits")) {
            let seconds: u64 = wait.split(' ').find_map(|word| word.parse().ok()).unwrap();
            assert!((1..=60).contains(&seconds), "{wait}");
        }
        const { assert!(RUN_SECONDS < 3600) };
    }

    #[test]
    fn the_numbers_are_the_designs() {
        for number in [
            "atmost kill-within-a-second 1000",
            "atmost storm-pause-time 1000",
            "atmost threads-pause-time 200",
            "atmost fifo-within-100ms",
            "within limited-share 450 550",
            "check eintr-none '^eintr 0 rounds [0-9]+$'",
            "sleep 0.5\nlacks fifo-held",
        ] {
            assert!(SCRIPT.contains(number), "{number}");
        }
        assert!(SCRIPT.contains("refused jobs-exec \"the container is paused\""));
        assert!(TICKER.contains("sleep 0.01"));
    }

    #[test]
    fn the_programs_the_script_runs_are_the_ones_the_disk_gets() {
        for program in ["/probe/ticker.sh", "/probe/handler.sh", "/probe/storm.sh"] {
            assert!(SCRIPT.contains(program), "{program}");
        }
        for program in ["/probe/eintr 12", "/probe/fifo-reader /fifo/f", "/probe/watch stopped", "/probe/watch quiet", "/probe/spin 64"] {
            assert!(SCRIPT.contains(program), "{program}");
        }
        // The lines the programs say are those the script reads.
        assert!(EINTR_C.contains("\"eintr %ld rounds %ld\\n\""));
        assert!(FIFO_C.contains("\"line %s at %ld\\n\"") && FIFO_C.contains("fifo-reader: ready"));
        // The script compares that time with its own `millis`.
        assert!(FIFO_C.contains("CLOCK_BOOTTIME") && HULL_HELPERS.contains("uptime_ns"));
        for line in ["parent: ready", "parent: stopped", "parent: continued", "child: continued"] {
            assert!(WATCH_C.contains(line), "{line}");
        }
        assert!(HANDLER.contains("handled-term") && HANDLER.contains("handler-ready"));
    }

    #[test]
    fn pause_comes_from_hull_and_the_state_names_it() {
        let state = include_str!("../../../../../userspace/programs/systools/src/hull/state.rs");
        assert!(state.contains("\"paused\""));
        assert!(state.contains("pub const PAUSED: &str = \"the container is paused\""));
    }
}
