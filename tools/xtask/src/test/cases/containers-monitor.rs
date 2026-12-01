// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! hull-monitor watches a container that Hull runs, as conmon watches one
//! for Podman (Phase 18, ADRs 0635 and 0636): the steps of Podman's that
//! involve Hull, taken by a shell as alice. Dukovo's root is on Btrfs, and
//! a second disk, the one the containers-runtime case uses, holds busybox
//! as an OCI image layout, a test fixture (credits/oci-fixtures.md), with
//! the script.
//!
//! hull-monitor is started with the arguments Podman gives it for a
//! container that logs to a k8s-file, without Podman's pipes: it forks,
//! runs `hull create` with the pid file, and its parent ends. The script
//! waits for the pid file, finds the container created, and runs the
//! command `hull start`; the program's line comes to the log in the
//! k8s-file format. An exec session, a second hull-monitor with the
//! option `--exec-process-spec`, runs `hull exec` with the process file
//! and the option `--detach`, and its line and its exit file come. The
//! container ends at a TERM from `hull kill`: the monitor writes the exit
//! file and runs the exit command, and `hull delete` leaves nothing. The
//! steps that need Podman's pipes and sockets, the sync pipe, attach and
//! resize, are hull-monitor's own and wait for its driver, podman-steps.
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
/// each of its waits at its limit.
const RUN_SECONDS: u64 = 300;

/// The script, from its own folder on the disk.
pub(super) const SCRIPT: &str = r#"#!/bin/sh
disk=$(cd "$(dirname "$0")" && pwd)
store=$HOME/containers
b=$HOME/bundles/talk
mon=/tmp/containers-monitor
summary=/tmp/containers-monitor.txt
: > "$summary"
rm -rf "$mon" "$b"
mkdir -p "$mon/exits" "$mon/persist" "$mon/sockets" "$mon/exec/exits" "$b" "$store"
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

busybox=$(hull image unpack "$disk/busybox" "$store")
if [ -n "$busybox" ]; then pass unpack; else fail unpack "hull image unpack said nothing"; fi
(cd "$b" && hull spec --rootless)
sed -e 's/"terminal": true/"terminal": false/' \
	-e 's|"sh"$|"sh", "/probe/talk.sh"|' \
	-e "s|\"path\": \"rootfs\"|\"path\": \"$store/layers/$busybox\"|" \
	-e "s|\"mounts\": \\[|\"mounts\": [{\"destination\": \"/probe\", \"type\": \"bind\", \"source\": \"$disk\", \"options\": [\"rbind\", \"ro\"]},|" \
	"$b/config.json" > "$b/config.edited" && mv "$b/config.edited" "$b/config.json"

# As Podman starts conmon for a container that logs to a file.
sh=$(command -v sh)
hull-monitor --api-version 1 -c talk -u talk -r "$(command -v hull)" -b "$b" \
	-p "$mon/pidfile" -n talk --exit-dir "$mon/exits" --persist-dir "$mon/persist" \
	--socket-dir-path "$mon/sockets" --full-attach -l "k8s-file:$mon/talk.log" \
	--log-level debug --exit-command "$sh" --exit-command-arg -c \
	--exit-command-arg "echo cleaned up > $mon/cleanup" > "$mon/monitor.out" 2>&1 < /dev/null
wait_step pid-file "$mon/pidfile" '^[0-9]'
if hull state talk | grep -q '"status": "created"'; then pass created; else fail created "hull state talk"; fi
if hull start talk; then pass start; else fail start "hull start talk"; fi
wait_step log "$mon/talk.log" ' stdout F talk: hello$'

# An exec session, as Podman starts one with a process file.
mkdir -p "$mon/exec/bundle"
cat > "$mon/exec/process.json" <<EOF
{"args": ["sh", "-c", "echo exec: hello"], "cwd": "/", "env": ["PATH=/bin"], "user": {"uid": 0, "gid": 0}}
EOF
hull-monitor --api-version 1 -c talk -u exec1 -r "$(command -v hull)" -b "$mon/exec/bundle" \
	-p "$mon/exec/pidfile" -n talk --exit-dir "$mon/exec/exits" --persist-dir "$mon/exec" \
	--full-attach -l "k8s-file:$mon/exec.log" --log-level debug \
	-e --exec-process-spec "$mon/exec/process.json" > "$mon/exec.out" 2>&1 < /dev/null
wait_step exec-log "$mon/exec.log" ' stdout F exec: hello$'
wait_step exec-exit "$mon/exec/exits/talk" '^0$'

# The end: TERM, the exit file, the exit command, and delete.
if hull kill talk TERM; then pass kill; else fail kill "hull kill talk TERM"; fi
wait_step exit-file "$mon/exits/talk" '^0$'
wait_step exit-command "$mon/cleanup" '^cleaned up$'
if hull delete talk; then pass delete; else fail delete "hull delete talk"; fi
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
    about: "hull-monitor watches a container Hull runs, as conmon does for Podman (ADRs 0635 and 0636), the steps that involve Hull: started with Podman's arguments, it runs hull create and writes the pid file; hull start, and the program's line in the k8s-file log; an exec session runs hull exec with a process file, and its line and exit file come; hull kill TERM, the exit file with status 0, the exit command, and hull delete",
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
    fn the_monitor_runs_hull_for_the_container_and_the_exec_session() {
        assert_eq!(SCRIPT.matches("hull-monitor --api-version 1").count(), 2);
        assert_eq!(SCRIPT.matches("-r \"$(command -v hull)\"").count(), 2);
        assert!(SCRIPT.contains("-e --exec-process-spec"));
        assert!(SCRIPT.contains("/probe/talk.sh") && TALK.contains("talk: hello"));
        for command in ["start", "kill", "delete", "state"] {
            assert!(SCRIPT.contains(&format!("hull {command} talk")), "hull {command}");
        }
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
