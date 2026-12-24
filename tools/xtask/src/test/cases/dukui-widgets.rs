// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Menus and attached dialogs of DukUI apps under a window server (design
//! row 45.7, PR 4b-1). alice signs in and starts a window server built for
//! test images, as the `dukui-input` test does, from the same disk of
//! programs, and runs a script as the desktop's command. The script starts
//! one whole DukUI app, `dukui-test widgets`, whose window holds a menu
//! bar with the menu File (Stamp and Delete the Note) and the button Mark,
//! and drives it with the driver (`dukui-driver`); everything they say goes
//! to the kernel's log, where the host reads it:
//!
//! - F10 opens File as a popup of the window server's, the keyboard is on
//!   Stamp, and Enter runs it and closes the menu;
//! - a click on File opens it again, Escape closes it and runs nothing;
//! - a second click opens it with nothing lit, the second Down is on Delete
//!   the Note and Enter runs it, which opens the dialog "Delete the note?",
//!   attached to the window, with the keyboard on its default button,
//!   Delete;
//! - while the dialog is open a click on Mark runs nothing, as the window
//!   server refuses the input of the dimmed window under it;
//! - Enter presses Delete, the dialog goes, and a click on Mark runs;
//! - a drag of the card Note onto the card Shelf (`dukui-driver drag`)
//!   drops Note's text on Shelf, which says `dropped: Note text`, and
//!   ends Note's drag with `drag done: Move`;
//! - Alt+F4 closes the window, and the desktop ends with the script.
//!
//! The menu's items and the dialog's buttons are reached with keys: their
//! nodes sit in the window's tree at its corner (docs/deferred.md), so a
//! click on one would land elsewhere.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs, which waits as `dukui-input`'s does for
/// each line an app says before it takes the next step.
///
/// `stopped`, `focused`, `heard` and `retried` are those of `dukui-input`;
/// `gone` runs `find` until it finds nothing, for a minute. `quiet` waits
/// a second and fails when the app said the line, which a click that the
/// window server refused must not make.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-widgets.said
F=${XDG_RUNTIME_DIR:-/tmp}/dukui-widgets.found
: >$O
heard() { n=0; until grep -qs "$1" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "dukui-widgets: no $1" >$L; return 1; fi; sleep 0.2; done; }
quiet() { sleep 1; if grep -qs "$1" $O; then echo "dukui-widgets: $2" >$L; exit 1; fi; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-widgets: no $*" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
gone() { n=0; while $D/dukui-driver find "$@" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-widgets: still $*" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; }
stopped() { n=0; until $D/dukui-driver focus >$F 2>&1 && grep -qx "focus $1" $F; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-widgets: no focus $1" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
focused() { n=0; until $D/dukui-driver windows 2>&1 | grep -q "^\* [0-9]* $1 "; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-widgets: $1 has no keyboard" >$L; $D/dukui-driver windows >$L 2>&1; return 1; fi; sleep 0.5; done; }
echo 'dukui-widgets: start' >$L
$D/dukui-test widgets 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiWidgets 60 >$L 2>&1
focused org.dukovo.DukuiWidgets
echo 'dukui-widgets: focus' >$L
retried find menu-item File
echo 'dukui-widgets: keys' >$L
$D/dukui-driver keys f10 >$L 2>&1
retried find menu-item Stamp
stopped 'menu-item Stamp'
$D/dukui-driver keys enter >$L 2>&1
heard 'ran widgets stamp'
gone menu-item Stamp
echo 'dukui-widgets: pointer' >$L
retried click menu-item File
retried find menu-item Stamp
: >$O
$D/dukui-driver keys esc >$L 2>&1
gone menu-item Stamp
quiet 'ran widgets' 'Escape ran an item'
echo 'dukui-widgets: item' >$L
retried click menu-item File
retried find menu-item Delete the Note
$D/dukui-driver keys down down >$L 2>&1
stopped 'menu-item Delete the Note'
$D/dukui-driver keys enter >$L 2>&1
echo 'dukui-widgets: dialog' >$L
retried find heading Delete the note?
stopped 'button Delete'
$D/dukui-driver windows >$L 2>&1
: >$O
retried click button Mark
quiet 'ran widgets mark' 'the window under the dialog took a click'
echo 'dukui-widgets: answer' >$L
$D/dukui-driver keys enter >$L 2>&1
heard 'ran widgets delete'
gone heading Delete the note?
retried click button Mark
heard 'ran widgets mark'
echo 'dukui-widgets: drag' >$L
retried drag label Note to label Shelf
heard 'dropped: Note text'
heard 'drag done: Move'
echo 'dukui-widgets: close' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
wait
echo 'dukui-widgets: done' >$L
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_WIDGETS_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-widgets",
    about: "menus and attached dialogs of a DukUI app under a window server: dukui-test widgets runs one whole app with a menu bar and a button; F10 opens a menu as a popup, the keyboard is on its first item and Enter runs it; a click opens the menu and Escape closes it; a click opens it again, Down twice and Enter run an item that opens a dialog attached to the window, with the keyboard on its default button; a click on the window under the dialog runs nothing; Enter answers the dialog and a click on the window runs again; a drag of one card onto another drops its text and ends the drag with a move; Alt+F4 closes the window",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_widgets,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn dukui_widgets(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // F10 opens the menu with the keyboard on its first item, and Enter
    // runs it.
    vm.expect_anywhere("dukui-widgets: keys")?;
    vm.expect_anywhere("focus menu-item Stamp")?;
    vm.expect_anywhere("ran widgets stamp")?;

    // A click opens the menu, and Escape closes it.
    vm.expect_anywhere("dukui-widgets: pointer")?;

    // An item opens the dialog, which has the keyboard on its default
    // button, and the window under it takes no click.
    vm.expect_anywhere("dukui-widgets: item")?;
    vm.expect_anywhere("focus menu-item Delete the Note")?;
    vm.expect_anywhere("dukui-widgets: dialog")?;
    vm.expect_anywhere("focus button Delete")?;

    // Enter answers the dialog, and the window takes clicks again.
    vm.expect_anywhere("dukui-widgets: answer")?;
    vm.expect_anywhere("ran widgets delete")?;
    vm.expect_anywhere("ran widgets mark")?;

    // A drag of Note onto Shelf drops its text and ends with a move.
    vm.expect_anywhere("dukui-widgets: drag")?;
    vm.expect_anywhere("dropped: Note text")?;
    vm.expect_anywhere("drag done: Move")?;

    // The window is closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-widgets: close")?;
    vm.expect_anywhere("dukui-widgets: done")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app's ID, which is its window's title.
    const ID: &str = "org.dukovo.DukuiWidgets";

    #[test]
    fn the_script_is_shell() {
        let checked = std::process::Command::new("sh")
            .args(["-n", "-c", SCRIPT])
            .output()
            .expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    }

    #[test]
    fn the_script_says_each_marker_the_host_waits_for() {
        let markers =
            ["focus", "keys", "pointer", "item", "dialog", "answer", "drag", "close", "done"];
        for marker in markers {
            assert!(SCRIPT.contains(&format!("echo 'dukui-widgets: {marker}' >$L")), "{marker}");
        }
    }

    #[test]
    fn the_script_names_the_app_by_the_id_the_app_has() {
        assert!(SCRIPT.contains(ID));
        let source =
            include_str!("../../../../../userspace/programs/dukui/dukui-test/src/widgets.rs");
        assert!(source.contains(&format!("\"{ID}\"")));
    }

    #[test]
    fn the_script_names_the_nodes_by_the_names_the_app_gives_them() {
        let source =
            include_str!("../../../../../userspace/programs/dukui/dukui-test/src/widgets.rs");
        for name in [
            "File",
            "Stamp",
            "Delete the Note",
            "Delete the note?",
            "Delete",
            "Mark",
            "Note",
            "Shelf",
        ] {
            assert!(source.contains(&format!("\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn the_steps_come_in_the_order_the_host_reads_them() {
        let at = |needle: &str| SCRIPT.find(needle).unwrap_or_else(|| panic!("no {needle}"));
        let steps = [
            "dukui-test widgets",
            "keys f10",
            "heard 'ran widgets stamp'",
            "echo 'dukui-widgets: pointer'",
            "keys esc",
            "echo 'dukui-widgets: item'",
            "keys down down",
            "echo 'dukui-widgets: dialog'",
            "quiet 'ran widgets mark' 'the window",
            "echo 'dukui-widgets: answer'",
            "heard 'ran widgets delete'",
            "heard 'ran widgets mark'",
            "echo 'dukui-widgets: drag'",
            "drag label Note to label Shelf",
            "heard 'dropped: Note text'",
            "heard 'drag done: Move'",
            "keys alt+f4",
            "echo 'dukui-widgets: done'",
        ];
        let places: Vec<usize> = steps.iter().map(|step| at(step)).collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");
    }

    #[test]
    fn a_click_the_window_server_should_have_refused_ends_the_script_with_a_failure() {
        assert!(SCRIPT.contains("echo \"dukui-widgets: $2\" >$L; exit 1; fi"));
        assert!(SCRIPT.contains("'the window under the dialog took a click'"));
    }
}
