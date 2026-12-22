// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A DukUI app whose window server ends and is started again (design
//! section 25.4). alice signs in and starts a window server built for test
//! images, as the `dukui-input` test does, from the same disk of programs,
//! and runs a script as the desktop's command. The script starts one whole
//! DukUI app, `dukui-test notes`, whose window holds the button Count, a
//! label that says how often it was pressed and a bar as wide as the
//! window, and drives it with the driver (`dukui-driver`); everything they
//! say goes to the kernel's log, where the host reads it:
//!
//! - Count is pressed twice, and Super+Left snaps the window to the left
//!   half of its screen, which the bar's width shows;
//! - SIGUSR2 to the desktop has its window server end and another start in
//!   its place (ADR 0847), and the app says that it is connected to it;
//! - the new window server, which knows nothing of the app but the window's
//!   lasting name, is told the window's whole tree: the label still says
//!   two, and the bar is as wide as it was, so the window is snapped again;
//! - a click on Count is the third, so the app is the one that ran before;
//! - the program is started again with a link: it hands the link over to
//!   the app that runs and ends with status 0, and the app takes the link
//!   and posts a notification of it, which notifications(1) then lists
//!   (ADR 1040);
//! - Alt+F4 closes the window, and the desktop ends with the script.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs, which waits as `dukui-input`'s does for
/// each line the app says before it takes the next step.
///
/// `heard`, `retried` and `focused` are those of `dukui-input`. `wide`
/// waits until the bar's line, with its place and size, is (`=`) or is not
/// (`!=`) the one in the file it is given. `noted` waits until notifyd
/// lists a notification that reads as it is given. The script's parent is
/// the desktop, which keeps the session while window servers come and go.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
T=${XDG_RUNTIME_DIR:-/tmp}
O=$T/dukui-reconnect.said
F=$T/dukui-reconnect.found
: >$O
heard() { n=0; until grep -qs "$1" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "dukui-reconnect: no $1" >$L; return 1; fi; sleep 0.2; done; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-reconnect: no $*" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
focused() { n=0; until $D/dukui-driver windows 2>&1 | grep -q "^\* [0-9]* $1 "; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-reconnect: $1 has no keyboard" >$L; $D/dukui-driver windows >$L 2>&1; return 1; fi; sleep 0.5; done; }
wide() { n=0; until $D/dukui-driver find meter Width >$F 2>&1 && [ "$(cat $F)" $1 "$(cat $2)" ]; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-reconnect: the bar is not $1 $(cat $2)" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
noted() { n=0; until notifications 2>&1 | grep "$1" >$F; do n=$((n + 1)); if [ $n -gt 60 ]; then echo "dukui-reconnect: no notification $1" >$L; notifications >$F 2>&1; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
echo 'dukui-reconnect: start' >$L
$D/dukui-test notes 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiNotes 60 >$L 2>&1
focused org.dukovo.DukuiNotes
retried click button Count
heard 'counted 1'
retried click button Count
heard 'counted 2'
echo 'dukui-reconnect: snap' >$L
retried find meter Width
cp $F $T/dukui-reconnect.before
$D/dukui-driver keys super+left >$L 2>&1
wide != $T/dukui-reconnect.before
cp $F $T/dukui-reconnect.snapped
echo 'dukui-reconnect: restart' >$L
kill -USR2 $PPID
heard 'connected to a window server again'
echo 'dukui-reconnect: back' >$L
retried find label Counted 2
wide = $T/dukui-reconnect.snapped && echo 'dukui-reconnect: snapped again' >$L
focused org.dukovo.DukuiNotes
retried click button Count
heard 'counted 3'
$D/dukui-test notes notes://today >$F 2>&1
echo "dukui-reconnect: handed over $?" >$L
cat $F >$L
heard 'opened notes://today'
noted 'opened notes://today' && echo 'dukui-reconnect: notified' >$L
echo 'dukui-reconnect: close' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
wait
echo 'dukui-reconnect: done' >$L
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_RECONNECT_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-reconnect",
    about: "a DukUI app whose window server ends and is started again: dukui-test notes shows a button that counts; it is pressed twice and the window snapped to half of its screen; SIGUSR2 has the desktop start another window server, to which the app connects by itself; its window is there again with its count, snapped as it was and read through its whole accessibility tree, and the next click counts three; the program started again with a link hands it over to the app that runs, which posts a notification that notifications(1) lists; Alt+F4 closes it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_reconnect,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn dukui_reconnect(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // The button counts, and the window is snapped.
    vm.expect_anywhere("counted 2")?;
    vm.expect_anywhere("dukui-reconnect: snap")?;

    // The window server is started again, and the app finds the new one.
    vm.expect_anywhere("dukui-reconnect: restart")?;
    vm.expect_anywhere("connected to a window server again")?;

    // The window is back, as it was and where it was.
    vm.expect_anywhere("dukui-reconnect: back")?;
    vm.expect_anywhere("dukui-reconnect: snapped again")?;
    vm.expect_anywhere("counted 3")?;

    // A second launch hands its link over to the app and ends well, and
    // the app tells of it in a notification.
    vm.expect_anywhere("dukui-reconnect: handed over 0")?;
    vm.expect_anywhere("dukui-reconnect: notified")?;

    // The window is closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-reconnect: close")?;
    vm.expect_anywhere("dukui-reconnect: done")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str =
        include_str!("../../../../../userspace/programs/dukui/dukui-test/src/notes.rs");

    #[test]
    fn the_script_is_shell() {
        let checked =
            std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    }

    #[test]
    fn the_script_says_each_marker_the_host_waits_for() {
        for marker in ["snap", "restart", "back", "snapped again", "notified", "close", "done"] {
            assert!(SCRIPT.contains(&format!("echo 'dukui-reconnect: {marker}' >$L")), "{marker}");
        }
    }

    #[test]
    fn the_script_names_the_app_and_its_nodes_as_the_app_does() {
        for name in ["org.dukovo.DukuiNotes", "Count", "Width"] {
            assert!(SCRIPT.contains(name) && APP.contains(&format!("\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn the_script_waits_for_the_line_the_app_says_of_a_new_window_server() {
        let said = "connected to a window server again";
        let host =
            include_str!("../../../../../userspace/programs/dukui/dukui/src/host/connection.rs");
        assert!(SCRIPT.contains(said) && host.contains(said));
    }
}
