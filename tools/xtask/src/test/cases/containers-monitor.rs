// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! hull-monitor watches containers that Hull runs, as conmon watches them
//! for Podman (Phase 18, ADRs 0635 and 0636): the steps of Podman's that
//! involve Hull and its monitor, taken by a shell as alice, with
//! podman-steps (userspace/posix/podman-steps.c) for the pipes and the
//! socket a shell cannot use. Dukovo's root is on Btrfs, and a second
//! disk, the one the containers-runtime case uses, holds busybox as an OCI
//! image layout, a test fixture (credits/oci-fixtures.md), with the script.
//!
//! Each container's hull-monitor is started with the arguments Podman
//! gives it for a container that logs to a k8s-file, by podman-steps,
//! which makes the sync and start pipes, writes the start byte and keeps
//! the records the sync pipe brings. The monitor runs `hull create` with
//! the pid file, and the sync pipe's record is the number that file
//! holds. The script finds the container created and runs `hull start`.
//!
//! The first container's line comes to the log in the k8s-file format. An
//! exec session on it, a second hull-monitor given the process file with
//! the option `--exec-process-spec`, runs `hull exec` with that file and
//! the option `--detach`: the session's line comes to its log, and its
//! sync pipe and exit file bring the code it ended with. A second
//! container runs cat with its input open (`-i`): it sends back on stream
//! 2 of the attach socket the line podman-steps writes to it there, and
//! ends when podman-steps hangs up, which closes its input. A third, a
//! shell with a terminal (`-t`), takes the size written to the `ctl` fifo,
//! as `stty size` says through the attach socket, and ends at `exit`. The
//! first container ends at a TERM from `hull kill`: the monitor writes the
//! exit file and runs the exit command, and `hull delete` leaves nothing.
//!
//! Each wait is bounded by 30 seconds. The script says a line for each step
//! that failed and then that every step passed or how many did not; every
//! step's line is in /tmp/containers-monitor.txt.

use super::super::*;
use super::containers_runtime::run_steps;

/// The script the test runs, and the program its container runs, which
/// `containers_runtime::make_disk` puts on the disk.
pub(super) const SCRIPT_FILE: &str = "run-monitor.sh";
pub(super) const TALK_FILE: &str = "talk.sh";

/// How long the script may take, in seconds: the unpacking of busybox and
/// each of its waits at its limit, those of podman-steps among them.
const RUN_SECONDS: u64 = 600;

/// The script, from its own folder on the disk.
pub(super) const SCRIPT: &str = r#"#!/bin/sh
disk=$(cd "$(dirname "$0")" && pwd)
store=$HOME/containers
bundles=$HOME/bundles
mon=/tmp/containers-monitor
summary=/tmp/containers-monitor.txt
hull=$(command -v hull)
steps=/system/tests/posix/podman-steps
: > "$summary"
rm -rf "$mon" "$bundles/talk" "$bundles/cat" "$bundles/tty"
mkdir -p "$mon/exits" "$mon/sockets" "$mon/exec/exits" "$store"
failed=0
pass() { echo "containers-monitor: $1 ok" >> "$summary"; }
fail() {
	failed=$((failed + 1))
	echo "containers-monitor: $1 FAILED: $2" | tee -a "$summary" | cut -c 1-78
}
# written FILE TEXT: within 30 s, FILE holds TEXT.
written() {
	i=0
	while [ $i -lt 30 ]; do
		grep -q -e "$2" "$1" 2>/dev/null && return 0
		sleep 1
		i=$((i + 1))
	done
	return 1
}
# wait_step NAME FILE TEXT: a step that waits for TEXT in FILE.
wait_step() {
	if written "$2" "$3"; then pass "$1"; else fail "$1" "no '$3' in $2"; fi
}
# run_step NAME COMMAND...: a step that runs COMMAND.
run_step() {
	step=$1
	shift
	if "$@"; then pass "$step"; else fail "$step" "$*"; fi
}
# reported NAME FILE LINE: a step that finds LINE, whole, among the records
# of a sync pipe, which podman-steps keeps in FILE.
reported() {
	if grep -qxF -e "$3" "$2" 2>/dev/null; then pass "$1"; else fail "$1" "no '$3' in $2"; fi
}
# bundle NAME TERMINAL ARGUMENTS: the bundle of container NAME, busybox,
# whose process has a terminal or not and runs ARGUMENTS, JSON strings,
# with this disk at /probe.
bundle() {
	rm -rf "$bundles/$1"
	mkdir -p "$bundles/$1"
	(cd "$bundles/$1" && hull spec --rootless)
	sed -e "s/\"terminal\": true/\"terminal\": $2/" \
		-e "s|\"sh\"\$|$3|" \
		-e "s|\"path\": \"rootfs\"|\"path\": \"$store/layers/$busybox\"|" \
		-e "s|\"mounts\": \\[|\"mounts\": [{\"destination\": \"/probe\", \"type\": \"bind\", \"source\": \"$disk\", \"options\": [\"rbind\", \"ro\"]},|" \
		"$bundles/$1/config.json" > "$bundles/$1/config.edited" &&
		mv "$bundles/$1/config.edited" "$bundles/$1/config.json"
}
# monitor NAME OPTION...: hull-monitor for container NAME, started as
# Podman starts conmon for a container that logs to a k8s-file, by
# podman-steps, which keeps the sync pipe's record in $mon/NAME.sync.
monitor() {
	name=$1
	shift
	mkdir -p "$mon/persist/$name"
	"$steps" sync 1 hull-monitor --api-version 1 -c "$name" -u "$name" -r "$hull" \
		-b "$bundles/$name" -p "$mon/$name.pid" -n "$name" --exit-dir "$mon/exits" \
		--persist-dir "$mon/persist/$name" --socket-dir-path "$mon/sockets" --full-attach \
		-l "k8s-file:$mon/$name.log" --log-level debug "$@" \
		> "$mon/$name.sync" 2> "$mon/$name.out" < /dev/null
}
# created NAME: container NAME's pid file, the sync pipe's record of the
# number in it, its state, and hull start.
created() {
	wait_step "$1-pid-file" "$mon/$1.pid" '^[0-9]'
	reported "$1-sync-pipe" "$mon/$1.sync" "{\"data\": $(cat "$mon/$1.pid" 2>/dev/null)}"
	if hull state "$1" | grep -q '"status": "created"'; then
		pass "$1-created"
	else
		fail "$1-created" "hull state $1"
	fi
	run_step "$1-start" hull start "$1"
}

busybox=$(hull image unpack "$disk/busybox" "$store")
if [ -n "$busybox" ]; then pass unpack; else fail unpack "hull image unpack said nothing"; fi

# The first container, and its line in the log.
bundle talk false '"sh", "/probe/talk.sh"'
sh=$(command -v sh)
monitor talk --exit-command "$sh" --exit-command-arg -c \
	--exit-command-arg "echo cleaned up > $mon/cleanup"
created talk
wait_step log "$mon/talk.log" ' stdout F talk: hello$'

# An exec session on it, as Podman starts one with a process file: its
# line, and its code on the sync pipe, after the number in its pid file,
# and in its exit file.
mkdir -p "$mon/exec/bundle"
cat > "$mon/exec/process.json" <<EOF
{"args": ["sh", "-c", "echo exec: hello; exit 3"], "cwd": "/", "env": ["PATH=/bin"], "user": {"uid": 0, "gid": 0}}
EOF
"$steps" sync 2 hull-monitor --api-version 1 -c talk -u exec1 -r "$hull" -b "$mon/exec/bundle" \
	-p "$mon/exec/pidfile" -n talk --exit-dir "$mon/exec/exits" --persist-dir "$mon/exec" \
	--full-attach -l "k8s-file:$mon/exec.log" --log-level debug \
	-e --exec-process-spec "$mon/exec/process.json" > "$mon/exec.sync" 2> "$mon/exec.out" < /dev/null
wait_step exec-log "$mon/exec.log" ' stdout F exec: hello$'
reported exec-sync-pipe "$mon/exec.sync" "{\"data\": $(cat "$mon/exec/pidfile" 2>/dev/null)}"
reported exec-code "$mon/exec.sync" '{"data": 3}'
wait_step exec-exit "$mon/exec/exits/talk" '^3$'

# A container that runs cat with its input open: a line written to the
# attach socket comes back on stream 2, and cat ends once the client hangs
# up, when the monitor closes its input.
bundle cat false '"cat"'
monitor cat -i
created cat
if "$steps" attach "$bundles/cat/attach" "hello, cat" "hello, cat" > "$mon/cat.attach" 2>&1; then
	pass attach
else
	fail attach "$(tail -n 1 "$mon/cat.attach")"
fi
wait_step cat-exit "$mon/exits/cat" '^0$'
run_step cat-delete hull delete cat

# A container whose shell has a terminal: the size written to the ctl fifo
# reaches the terminal, as stty says through the attach socket, and the
# shell ends at exit.
bundle tty true '"sh"'
monitor tty -i -t
created tty
if [ -p "$bundles/tty/ctl" ] && echo "1 30 100" > "$bundles/tty/ctl"; then
	pass ctl
else
	fail ctl "no fifo $bundles/tty/ctl"
fi
if "$steps" attach "$bundles/tty/attach" "stty size" "30 100" exit > "$mon/tty.attach" 2>&1; then
	pass resize
else
	fail resize "$(tail -n 1 "$mon/tty.attach")"
fi
wait_step tty-exit "$mon/exits/tty" '^0$'
run_step tty-delete hull delete tty

# The first container's end: TERM, the exit file, the exit command, and
# delete.
run_step kill hull kill talk TERM
wait_step exit-file "$mon/exits/talk" '^0$'
wait_step exit-command "$mon/cleanup" '^cleaned up$'
run_step delete hull delete talk
if hull state talk 2>&1 | grep -q 'container does not exist'; then pass deleted; else fail deleted "talk is still there"; fi

if [ "$failed" -eq 0 ]; then
	echo "containers-monitor: every step passed"
else
	echo "containers-monitor: $failed steps FAILED"
fi
"#;

/// What the container runs: a line, then it waits for TERM, which a
/// process 1 takes only with a handler.
pub(super) const TALK: &str = r#"#!/bin/sh
trap 'exit 0' TERM
echo "talk: hello"
sleep 600 &
wait
"#;

/// Dukovo's root on Btrfs, and the disk `containers-runtime` uses.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    container_images_disk(64 * 1024, "IMAGES"),
];

/// The test.
pub const CASE: Case = Case {
    name: "containers-monitor",
    about: "hull-monitor watches containers Hull runs, as conmon does for Podman (ADRs 0635 and 0636), started with Podman's arguments and pipes by podman-steps: it runs hull create, writes the pid file and gives its number on the sync pipe; hull start, and the program's line in the k8s-file log; an exec session runs hull exec with a process file, and its line, its exit code on the sync pipe and its exit file come; a cat container sends back on stream 2 a line written to the attach socket; a size written to the ctl fifo reaches a container's terminal; hull kill TERM, the exit file with status 0, the exit command, and hull delete",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: containers_monitor,
    disks: DISKS,
    second: None,
};

fn containers_monitor(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("spark: mounted the FAT filesystem of vdb at /volumes/vdb")?;
    run_steps(vm, SCRIPT_FILE, "containers-monitor", RUN_SECONDS)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitor_runs_hull_for_the_containers_and_the_exec_session() {
        assert_eq!(SCRIPT.matches("hull-monitor --api-version 1").count(), 2);
        assert_eq!(SCRIPT.matches("-r \"$hull\"").count(), 2);
        assert!(SCRIPT.contains("-e --exec-process-spec"));
        assert!(SCRIPT.contains("/probe/talk.sh") && TALK.contains("talk: hello"));
        for command in ["state \"$1\"", "start \"$1\"", "kill talk", "delete talk"] {
            assert!(SCRIPT.contains(&format!("hull {command}")), "hull {command}");
        }
        for name in ["talk", "cat", "tty"] {
            assert!(SCRIPT.contains(&format!("\ncreated {name}\n")), "{name} is never started");
        }
    }

    #[test]
    fn podman_steps_makes_the_pipes_and_attaches() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/posix/podman-steps.c");
        assert!(source.exists(), "{} is gone", source.display());
        assert!(SCRIPT.contains("steps=/system/tests/posix/podman-steps"));
        assert_eq!(SCRIPT.matches("\"$steps\" sync 1 hull-monitor").count(), 1);
        assert_eq!(SCRIPT.matches("\"$steps\" sync 2 hull-monitor").count(), 1);
        assert_eq!(SCRIPT.matches("\"$steps\" attach ").count(), 2);
        assert!(SCRIPT.contains("monitor cat -i\n") && SCRIPT.contains("monitor tty -i -t\n"));
        assert!(SCRIPT.contains("\"1 30 100\" > \"$bundles/tty/ctl\""));
    }

    #[test]
    fn each_wait_is_bounded_by_30_seconds() {
        assert_eq!(SCRIPT.matches("while [ $i -lt 30 ]").count(), 1);
    }

    #[test]
    fn the_disk_is_the_one_containers_runtime_makes() {
        assert_eq!(DISKS[1].fat, CONTAINER_IMAGES);
    }
}
