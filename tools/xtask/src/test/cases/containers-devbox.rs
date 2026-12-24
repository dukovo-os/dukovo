// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A devbox is a container of the person's in which they are themselves, and
//! the Docker API answers on demand (Phase 18 step 7a, ADRs 1154, 1155 and
//! 1157). The disks are `containers-podman`'s, and the machine has no network
//! card, so that the devbox's init cannot install anything.
//!
//! Alice makes a devbox from the alpine fixture, which has no sudo: the init
//! says so and then `devbox: ready`. In it she is `alice` with her own Linux
//! id. A file she makes in her home folder from inside with a umask of 022
//! is hers with mode 0644 outside and inside, with no record. A file made
//! with `--root` is root's inside and keeps a record, which shows outside as
//! the forced mode 0600 (ADR 0632). A command resumes the devbox when it is
//! paused. The devbox stops within 6 seconds and is removed, and her home
//! folder stays. Then two `docker system dial-stdio`
//! at once each answer a ping with `OK`, and one API service runs.
//!
//! Every command runs under `timeout`. Each check says what it measured on
//! the serial log, `containers-devbox: ok STEP: ...` or `FAILED STEP: ...`.
//! Run the case with `--timeout 2400`.

use super::super::*;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 1500;

/// The test.
pub const CASE: Case = Case {
    name: "containers-devbox",
    about: "devbox makes a container from the alpine fixture with no sudo and no network, whose init says so and then that it is ready, in which alice is herself, a file she makes in her home folder from inside is hers with mode 0644 outside and inside, one made with --root is root's inside and keeps a record, a paused devbox is resumed for a command, the devbox stops within 6 seconds and is removed; then two docker system dial-stdio at once each answer /_ping with OK with one API service started (ADRs 1154, 1155 and 1157)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "3G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // No card: the harness then gives QEMU no network.
    qemu: &[],
    script: containers_devbox,
    disks: DISKS,
    second: None,
};

/// The steps, as alice.
const SCRIPT: &str = r#"# says STEP COMMAND...: as run, with the standard output alone in
# $out/STEP.said.
says() {
	run_name=$1
	shift
	timeout -k 2 "$seconds" "$@" > "$out/$run_name.said" 2> "$out/$run_name.out" < /dev/null
	code=$?
	cat "$out/$run_name.said" >> "$out/$run_name.out"
	echo "exit-status: $code" >> "$out/$run_name.out"
}
# services: the API services that run.
services() {
	ps -e -o args | grep -c 'system service [-]-time'
}
# ping N: one client of the API through dial-stdio, which keeps its input
# open while the answer comes.
ping() {
	{
		printf 'GET /_ping HTTP/1.1\r\nHost: d\r\n\r\n'
		sleep 30
	} | timeout -k 2 90 docker system dial-stdio > "$out/ping-$1.out" 2> "$out/ping-$1.err"
}

seconds=900
run load-alpine podman load -i "$disk/alpine.tar"
exits load-alpine 0

seconds=700
run create devbox create cdev --image "$alpine"
exits create 0
seconds=120
run logs podman logs cdev
check no-sudo '^devbox: no sudo in this image; use devbox enter --root to install packages$' "$out/logs.out"
check ready '^devbox: ready$' "$out/logs.out"
no_sudo_line=$(grep -n '^devbox: no sudo' "$out/logs.out" | head -n 1 | cut -d: -f1)
ready_line=$(grep -n '^devbox: ready$' "$out/logs.out" | head -n 1 | cut -d: -f1)
atleast ready-after-no-sudo "$((${no_sudo_line:-0} + 1))" "$ready_line"
says list devbox list --json
exits list 0
if jq -e "any(.name == \"cdev\" and .state == \"running\" and .image == \"$alpine\")" "$out/list.said" > /dev/null 2>&1; then
	pass listed "cdev runs $alpine"
else
	fail listed "cdev is not listed as running: $(head -c 160 "$out/list.said")"
fi

says who devbox run cdev -- id -un
exits who 0
equals who-name alice "$(cat "$out/who.said")"
says uid devbox run cdev -- id -u
equals who-id "$own" "$(cat "$out/uid.said")"
says root-id devbox run cdev --root -- id -u
exits root-id 0
equals root-is-0 0 "$(cat "$out/root-id.said")"
run status devbox run cdev -- sh -c 'exit 7'
exits status 7
mkdir -p "$HOME/sub"
says where sh -c 'cd "$HOME/sub" && exec devbox run cdev -- pwd'
equals where-inside-home "$HOME/sub" "$(cat "$out/where.said")"

# A file she makes in her home folder is the same file as one made outside.
rm -f "$HOME/from-inside" "$HOME/from-root"
run make-own devbox run cdev -- sh -c 'umask 022 && echo mine > "$1"' sh "$HOME/from-inside"
exits make-own 0
equals own-outside "alice 644" "$(stat -c '%U %a' "$HOME/from-inside" 2> /dev/null)"
says own-inside devbox run cdev -- stat -c '%U %a' "$HOME/from-inside"
equals own-inside-shows "alice 644" "$(cat "$out/own-inside.said")"
# The container's root's file keeps a record of its owner and mode, so that
# its real mode is the forced 0600.
run make-root devbox run cdev --root -- sh -c 'umask 022 && echo root > "$1"' sh "$HOME/from-root"
exits make-root 0
says root-inside devbox run cdev --root -- stat -c '%U %a' "$HOME/from-root"
equals root-inside-shows "root 644" "$(cat "$out/root-inside.said")"
equals root-outside "alice 600" "$(stat -c '%U %a' "$HOME/from-root" 2> /dev/null)"

run pause podman pause cdev
exits pause 0
run resumed devbox run cdev -- true
exits resumed 0

run remove-running devbox remove cdev
if [ "$code" != 0 ]; then pass running-kept "exit $code"; else fail running-kept "a running devbox was removed without --force"; fi
began=$(date +%s)
run stop devbox stop cdev
took=$(($(date +%s) - began))
exits stop 0
atmost stop-seconds 6 "$took"
run exit-code podman inspect --format '{{.State.ExitCode}}' cdev
check stop-clean '^0$' "$out/exit-code.out"
run remove devbox remove cdev
exits remove 0
run ps-after podman ps -a --format '{{.Names}}'
exits ps-after 0
lacks removed '^cdev$' "$out/ps-after.out"
equals home-kept mine "$(cat "$HOME/from-inside" 2> /dev/null)"

# Two callers at once get one API service.
equals no-service 0 "$(services)"
ping 1 &
first=$!
ping 2 &
second=$!
wait "$first" "$second"
check ping-1 '^OK' "$out/ping-1.out"
check ping-2 '^OK' "$out/ping-2.out"
shows "$out/ping-1.err"
shows "$out/ping-2.err"
equals one-service 1 "$(services)"
"#;

/// Writes the case's script into `staged`, the folder of the disk of
/// archives.
pub(super) fn stage(staged: &Path) -> Result<(), String> {
    let text = super::containers_podman::script("containers-devbox", SCRIPT)?;
    let path = staged.join("run-devbox.sh");
    std::fs::write(&path, text).map_err(|err| format!("writing {}: {err}", path.display()))
}

fn containers_devbox(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, true)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    run_script(vm, "run-devbox.sh", "containers-devbox", RUN_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_of_the_script_runs_under_a_helper_with_a_deadline() {
        for line in SCRIPT.lines().map(str::trim) {
            let command = ["devbox ", "podman ", "docker "].iter().any(|c| line.starts_with(c));
            // The log lines of the init start with its name and a colon.
            assert!(!command, "{line}");
        }
        assert!(SCRIPT.contains("| timeout -k 2 90 docker system dial-stdio"));
    }

    #[test]
    fn the_machine_has_no_card_and_the_script_is_staged() {
        assert!(CASE.qemu.is_empty());
        let text = super::super::containers_podman::script("containers-devbox", SCRIPT).unwrap();
        assert!(text.ends_with("finish\n"));
        let podman = include_str!("containers-podman.rs");
        assert!(podman.contains("super::containers_devbox::stage(root)?;"));
    }
}
