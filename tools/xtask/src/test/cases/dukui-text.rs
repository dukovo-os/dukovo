// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text editing in DukUI apps under a window server (design row 45.7, PR
//! 3b). alice signs in and starts a window server built for test images,
//! as the `dukui-input` test does, from the same disk of programs, and
//! runs a script as the desktop's command. The script starts one whole
//! DukUI app, `dukui-test text`, whose window holds the text fields Name
//! and Arabic and the text area Notes, and drives it with the driver
//! (`dukui-driver`); everything they say goes to the kernel's log, where
//! the host reads it:
//!
//! - a click puts the keyboard in Name, `cafe` is typed with keys and
//!   Backspace takes the `e` away;
//! - the accent and the letter that a dead key and `e` make are played by
//!   the test input method: the layout of a test image is the US one,
//!   which has no dead key, so the accent is composed and `é` committed,
//!   as the window host does for a dead key's accent and its letter, and
//!   the field says `name=café`;
//! - the input method composes `にほ`, the driver reads what the window
//!   told windowd of its text (`café`, the cursor after it), the input
//!   method commits `日本`, and the field says `name=café日本` and tells
//!   windowd the longer text;
//! - the input method deletes the three bytes of `本` before the cursor
//!   (the protocol counts bytes), and the field says `name=café日`;
//! - Tab moves the keyboard to Arabic, which tells windowd it is empty,
//!   and `سلام` is committed there;
//! - Shift+Tab goes back to Name, `xyz` is typed, and one Ctrl+Z brings
//!   back `café日`: the typing is one run;
//! - the text of Name is selected, a middle click on Notes pastes
//!   nothing, as middle-click paste is off, and `ok` typed in Notes is
//!   all it holds;
//! - Alt+F4 closes the window, and the desktop ends with the script.
//!
//! Each line the app says is read from a file the script keeps, which is
//! emptied before each step so that a line that an earlier step said is
//! never taken for this step's, and the script says it heard the line,
//! which is what the host waits for.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs, which waits as `dukui-input`'s does for
/// each line the app says before it takes the next step.
///
/// `did` empties the file the app's lines are in and runs the driver.
/// `heard` waits until a line the app said matches, as a whole line, and
/// says so. `texted` runs `text-input` until the line it says matches, and
/// logs it: the window tells windowd of a change in its text after the
/// frame that shows it. `stopped` waits until the driver says the node
/// the window with the keyboard has the focus on is the one it is given.
/// `focused` waits until the window of an app has the keyboard. `retried`
/// runs the driver again until it succeeds, for a minute, and logs what
/// the run that succeeded said, or the last run's failure.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-text.said
F=${XDG_RUNTIME_DIR:-/tmp}/dukui-text.found
: >$O
did() { : >$O; $D/dukui-driver "$@" >$L 2>&1; }
heard() { n=0; until grep -qs "$1" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "dukui-text: no $1" >$L; return 1; fi; sleep 0.2; done; echo "dukui-text: heard $1" >$L; }
texted() { n=0; until $D/dukui-driver text-input >$F 2>&1 && grep -q "$1" $F; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-text: no text-input $1" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-text: no $*" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
stopped() { n=0; until $D/dukui-driver focus >$F 2>&1 && grep -qx "focus $1" $F; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-text: no focus $1" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
focused() { n=0; until $D/dukui-driver windows 2>&1 | grep -q "^\* [0-9]* $1 "; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-text: $1 has no keyboard" >$L; $D/dukui-driver windows >$L 2>&1; return 1; fi; sleep 0.5; done; }
echo 'dukui-text: start' >$L
$D/dukui-test text 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiText 60 >$L 2>&1
focused org.dukovo.DukuiText
echo 'dukui-text: focus' >$L
retried click field Name
stopped 'field Name'
echo 'dukui-text: keys' >$L
did type cafe
heard '^name=cafe$'
did keys backspace
heard '^name=caf$'
echo 'dukui-text: accent' >$L
did compose ´
did commit é
heard '^name=café$'
echo 'dukui-text: compose' >$L
did compose にほ
texted 'cursor 5 text "café"'
did commit 日本
heard '^name=café日本$'
texted 'cursor 11 text "café日本"'
echo 'dukui-text: delete' >$L
did delete-around 3 0
heard '^name=café日$'
echo 'dukui-text: arabic' >$L
did keys tab
stopped 'field Arabic'
texted 'cursor 0 text ""'
did commit سلام
heard '^arabic=سلام$'
echo 'dukui-text: undo' >$L
did keys shift+tab
stopped 'field Name'
did type xyz
heard '^name=café日xyz$'
did keys ctrl+z
heard '^name=café日$'
echo 'dukui-text: middle' >$L
did keys ctrl+a
retried click middle field Notes
retried click field Notes
stopped 'field Notes'
did type ok
heard '^notes=ok$'
echo 'dukui-text: close' >$L
did keys alt+f4
wait
echo 'dukui-text: done' >$L
"#;

/// What the host reads in the log, in the order the script says it, to know
/// that a step did what it should: the lines the script says it heard, and
/// the lines of what the window told windowd of its text.
const SAYS: [&str; 20] = [
    "dukui-text: focus",
    "focus field Name",
    "dukui-text: heard ^name=cafe$",
    "dukui-text: heard ^name=caf$",
    "dukui-text: heard ^name=café$",
    "cursor 5 text \"café\"",
    "dukui-text: heard ^name=café日本$",
    "cursor 11 text \"café日本\"",
    "dukui-text: heard ^name=café日$",
    "dukui-text: arabic",
    "focus field Arabic",
    "cursor 0 text \"\"",
    "dukui-text: heard ^arabic=سلام$",
    "dukui-text: undo",
    "dukui-text: heard ^name=café日xyz$",
    "dukui-text: heard ^name=café日$",
    "dukui-text: middle",
    "focus field Notes",
    "dukui-text: heard ^notes=ok$",
    "dukui-text: done",
];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_TEXT_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-text",
    about: "text editing in a DukUI app under a window server: dukui-test text runs one whole app with the text fields Name and Arabic and the text area Notes; keys type cafe and Backspace takes a letter away, the test input method plays the accent and its letter (the US layout has no dead key), composes にほ while the driver reads the text and the cursor the window told windowd of, commits 日本 and deletes the last character around the cursor by its bytes; Tab moves to Arabic, where the input method commits Arabic letters; one Ctrl+Z brings back the text before a run of typing; a middle click pastes nothing while middle-click paste is off; Alt+F4 closes the window",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_text,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn dukui_text(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // Each step ends in a line the script says once it saw the app or the
    // window's text input say what the step should have made.
    for said in SAYS {
        vm.expect_anywhere(said)?;
    }
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app's ID, which is its window's title.
    const ID: &str = "org.dukovo.DukuiText";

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
        for marker in ["focus", "arabic", "undo", "middle", "done"] {
            assert!(SCRIPT.contains(&format!("echo 'dukui-text: {marker}' >$L")), "{marker}");
        }
    }

    #[test]
    fn the_script_names_the_app_by_the_id_the_app_has() {
        assert!(SCRIPT.contains(ID));
        let source = include_str!("../../../../../userspace/programs/dukui/dukui-test/src/text.rs");
        assert!(source.contains(&format!("\"{ID}\"")));
    }

    #[test]
    fn the_script_waits_for_each_line_the_host_reads_it_say_it_heard() {
        for said in SAYS.iter().filter_map(|said| said.strip_prefix("dukui-text: heard ")) {
            assert!(SCRIPT.contains(&format!("heard '{said}'")), "{said}");
        }
    }

    #[test]
    fn the_script_reads_the_text_input_for_each_line_the_host_reads_of_it() {
        for said in SAYS.iter().filter(|said| said.starts_with("cursor ")) {
            assert!(SCRIPT.contains(&format!("texted '{said}'")), "{said}");
        }
    }

    #[test]
    fn the_script_stops_where_the_host_reads_it_stop() {
        for said in SAYS.iter().filter(|said| said.starts_with("focus ")) {
            let stop = said.strip_prefix("focus ").expect("a stop");
            assert!(SCRIPT.contains(&format!("stopped '{stop}'")), "{stop}");
        }
    }

    #[test]
    fn what_the_script_waits_for_is_said_in_the_order_the_host_reads_it() {
        let at = |needle: &str| SCRIPT.find(needle).unwrap_or_else(|| panic!("no {needle}"));
        let steps = [
            "dukui-test text",
            "retried click field Name",
            "did type cafe",
            "did keys backspace",
            "did compose ´",
            "did commit é",
            "did compose にほ",
            "texted 'cursor 5 text \"café\"'",
            "did commit 日本",
            "texted 'cursor 11 text \"café日本\"'",
            "did delete-around 3 0",
            "did keys tab",
            "texted 'cursor 0 text \"\"'",
            "did commit سلام",
            "did keys shift+tab",
            "did type xyz",
            "did keys ctrl+z",
            "did keys ctrl+a",
            "retried click middle field Notes",
            "did type ok",
            "did keys alt+f4",
            "echo 'dukui-text: done'",
        ];
        let places: Vec<usize> = steps.iter().map(|step| at(step)).collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");
    }

    #[test]
    fn each_line_that_a_later_step_says_again_is_waited_for_from_an_emptied_file() {
        // `heard '^name=café日$'` is satisfied by the delete step's line
        // for as long as the file holds it, so each step that waits for a
        // line empties the file first, with `did`.
        let lines: Vec<&str> = SCRIPT.lines().collect();
        for (at, line) in lines.iter().enumerate().filter(|(_, line)| line.starts_with("heard '")) {
            let before = lines[at - 1];
            assert!(before.starts_with("did "), "{line} follows {before}");
        }
    }

    #[test]
    fn a_count_of_bytes_deletes_the_character_the_script_means() {
        // The delete step takes the three bytes of 本 before the cursor.
        assert_eq!("本".len(), 3);
        assert_eq!("café日本".len(), 11);
        assert_eq!("café".len(), 5);
        assert!(SCRIPT.contains("did delete-around 3 0"));
    }
}
