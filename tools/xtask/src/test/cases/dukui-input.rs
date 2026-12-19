// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys, the palette and the clipboard of DukUI apps under a window
//! server (design row 45.7, PR 3a). alice signs in and starts a window
//! server built for test images, as the `dukui-window` test does, from
//! the same disk of programs, and runs a script as the desktop's command.
//! The script starts two whole DukUI apps, the pad (`dukui-test input
//! pad`) and the copier (`dukui-test input copier`), and drives them with
//! the driver, `dukui-driver`; everything they say goes to the kernel's
//! log, where the host reads it:
//!
//! - Tab moves the focus through the pad's four buttons and around to
//!   the first, and after each key the driver says the node the window's
//!   tree gives the focus, which is what the screen reader reads;
//! - Ctrl+M runs the pad's Mark;
//! - Ctrl+Shift+P opens the palette, typing `stamp` leaves Stamp alone in
//!   the list, and Enter runs it;
//! - the copier, a second program, copies its text after Ctrl+C is sent
//!   to it, and the pad, after Alt+Tab brings it back, pastes that text
//!   after Ctrl+V;
//! - a paste that the pad asks for from a task two seconds after a key
//!   gets nothing, as the window server gives the clipboard's data only
//!   within a second of the window's own input;
//! - each window is closed with Alt+F4, and the desktop ends with the
//!   script.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs, which waits as `dukui-window`'s does for
/// each line an app says before it takes the next step.
///
/// `stopped` waits until the driver says the node the window with the
/// keyboard has the focus on is the one it is given, and logs the line:
/// a key is handled once the app has run it and described itself again,
/// so the first answer may still be the stop before. `focused` waits
/// until the window of an app has the keyboard. `retried` runs the
/// driver again until it succeeds, for a minute, and logs what the run
/// that succeeded said, or the last run's failure.
const SCRIPT: &str = "\
D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-input.said
F=${XDG_RUNTIME_DIR:-/tmp}/dukui-input.found
: >$O
heard() { n=0; until grep -qs \"$1\" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo \"dukui-input: no $1\" >$L; return 1; fi; sleep 0.2; done; }
retried() { n=0; until $D/dukui-driver \"$@\" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo \"dukui-input: no $*\" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
stopped() { n=0; until $D/dukui-driver focus >$F 2>&1 && grep -qx \"focus $1\" $F; do n=$((n + 1)); if [ $n -gt 120 ]; then echo \"dukui-input: no focus $1\" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
focused() { n=0; until $D/dukui-driver windows 2>&1 | grep -q \"^\\* [0-9]* $1 \"; do n=$((n + 1)); if [ $n -gt 120 ]; then echo \"dukui-input: $1 has no keyboard\" >$L; $D/dukui-driver windows >$L 2>&1; return 1; fi; sleep 0.5; done; }
echo 'dukui-input: start' >$L
$D/dukui-test input pad 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiInputPad 60 >$L 2>&1
focused org.dukovo.DukuiInputPad
echo 'dukui-input: focus' >$L
stopped 'button Mark'
$D/dukui-driver keys tab >$L 2>&1
stopped 'button Stamp'
$D/dukui-driver keys tab >$L 2>&1
stopped 'button Paste'
$D/dukui-driver keys tab >$L 2>&1
stopped 'button Paste Later'
$D/dukui-driver keys tab >$L 2>&1
stopped 'button Mark'
echo 'dukui-input: shortcut' >$L
$D/dukui-driver keys ctrl+m >$L 2>&1
heard 'ran pad mark'
echo 'dukui-input: palette' >$L
$D/dukui-driver keys ctrl+shift+p >$L 2>&1
retried find dialog Command Palette
retried find search-field Search commands
$D/dukui-driver type stamp >$L 2>&1
retried find item Stamp
if $D/dukui-driver find item Mark >$F 2>&1; then echo 'dukui-input: the palette did not filter' >$L; exit 1; fi
$D/dukui-driver keys enter >$L 2>&1
heard 'ran pad stamp'
echo 'dukui-input: copy' >$L
$D/dukui-test input copier 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiInputCopier 60 >$L 2>&1
focused org.dukovo.DukuiInputCopier
$D/dukui-driver keys ctrl+c >$L 2>&1
heard 'copied copier'
echo 'dukui-input: paste' >$L
$D/dukui-driver keys alt+tab >$L 2>&1
focused org.dukovo.DukuiInputPad
$D/dukui-driver keys ctrl+v >$L 2>&1
heard 'pasted pad data text from the copier'
echo 'dukui-input: timer' >$L
stopped 'button Mark'
$D/dukui-driver keys tab tab tab >$L 2>&1
stopped 'button Paste Later'
$D/dukui-driver keys enter >$L 2>&1
heard 'pasted pad none'
# The global shortcut check goes here: it is the lead's, and runs after the
# timer's paste with both windows still open.
echo 'dukui-input: close' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
focused org.dukovo.DukuiInputCopier
$D/dukui-driver keys alt+f4 >$L 2>&1
wait
echo 'dukui-input: done' >$L
";

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_INPUT_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-input",
    about: "keys, the palette and the clipboard of DukUI apps under a window server: dukui-test input runs two whole apps; Tab moves the focus through the pad's four buttons and around, and the driver says the node the window's tree gives the focus after each key; Ctrl+M runs a command; Ctrl+Shift+P opens the palette, typing filters it and Enter runs an entry; a second app copies its text after a key it is sent, and the first pastes it after a key of its own; a paste its task asks for two seconds after a key gets nothing",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_input,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn dukui_input(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // Tab moves the focus from stop to stop and around, and the tree
    // names each stop as the reader reads it.
    vm.expect_anywhere("dukui-input: focus")?;
    for stop in ["Mark", "Stamp", "Paste", "Paste Later", "Mark"] {
        vm.expect_anywhere(&format!("focus button {stop}"))?;
    }

    // A shortcut runs its command.
    vm.expect_anywhere("dukui-input: shortcut")?;
    vm.expect_anywhere("ran pad mark")?;

    // The palette opens, typing filters it, and Enter runs the entry.
    vm.expect_anywhere("dukui-input: palette")?;
    vm.expect_anywhere("dialog Command Palette ")?;
    vm.expect_anywhere("item Stamp ")?;
    vm.expect_anywhere("ran pad stamp")?;

    // A second program copies after a key it was sent, and the pad
    // pastes it after a key of its own.
    vm.expect_anywhere("dukui-input: copy")?;
    vm.expect_anywhere("copied copier")?;
    vm.expect_anywhere("dukui-input: paste")?;
    vm.expect_anywhere("pasted pad data text from the copier")?;

    // A paste that a timer asks for gets nothing.
    vm.expect_anywhere("dukui-input: timer")?;
    vm.expect_anywhere("focus button Paste Later")?;
    vm.expect_anywhere("pasted pad none")?;

    // The global shortcut check is the lead's: it comes here, before the
    // windows close.

    // The windows are closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-input: close")?;
    vm.expect_anywhere("dukui-input: done")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The apps' IDs, which are their windows' titles.
    const PAD: &str = "org.dukovo.DukuiInputPad";
    const COPIER: &str = "org.dukovo.DukuiInputCopier";

    fn the_syntax_of(script: &str) {
        let checked = std::process::Command::new("sh")
            .args(["-n", "-c", script])
            .output()
            .expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    }

    #[test]
    fn the_script_is_shell() {
        the_syntax_of(SCRIPT);
    }

    #[test]
    fn the_script_says_each_marker_the_host_waits_for() {
        let markers = [
            "focus", "shortcut", "palette", "copy", "paste", "timer", "close", "done",
        ];
        for marker in markers {
            assert!(SCRIPT.contains(&format!("echo 'dukui-input: {marker}' >$L")), "{marker}");
        }
    }

    #[test]
    fn the_script_names_the_apps_by_the_ids_the_apps_have() {
        assert!(SCRIPT.contains(PAD) && SCRIPT.contains(COPIER));
        let source = include_str!("../../../../../userspace/programs/dukui/dukui-test/src/input.rs");
        assert!(source.contains(&format!("\"{PAD}\"")));
        assert!(source.contains(&format!("\"{COPIER}\"")));
    }

    #[test]
    fn the_pad_is_pasted_into_only_after_the_copier_copied_and_the_timer_comes_last() {
        let at = |needle: &str| SCRIPT.find(needle).unwrap_or_else(|| panic!("no {needle}"));
        let steps = [
            "dukui-test input pad",
            "stopped 'button Mark'",
            "keys ctrl+m",
            "keys ctrl+shift+p",
            "heard 'ran pad stamp'",
            "dukui-test input copier",
            "keys ctrl+c",
            "heard 'copied copier'",
            "keys alt+tab",
            "keys ctrl+v",
            "heard 'pasted pad data text from the copier'",
            "keys tab tab tab",
            "heard 'pasted pad none'",
            "The global shortcut check goes here",
            "echo 'dukui-input: close'",
            "echo 'dukui-input: done'",
        ];
        let places: Vec<usize> = steps.iter().map(|step| at(step)).collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");
    }

    #[test]
    fn a_palette_that_does_not_filter_ends_the_script_with_a_failure() {
        assert!(SCRIPT.contains("the palette did not filter' >$L; exit 1; fi"));
    }

    #[test]
    fn a_stop_the_script_waits_for_is_one_the_host_reads_in_the_log() {
        for stop in ["Mark", "Stamp", "Paste", "Paste Later"] {
            assert!(SCRIPT.contains(&format!("stopped 'button {stop}'")), "{stop}");
        }
    }
}
