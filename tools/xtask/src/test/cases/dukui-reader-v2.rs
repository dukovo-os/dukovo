// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's screen reader and a program that describes its window
//! in version 2 of the accessibility protocol (ADRs 1020 and 1021). The
//! computer starts as the *desktop-reader* case does, with the kernel
//! flags *speech* and *reader-log*, and alice starts the desktop with
//! the terminal. In it she starts `window-test access v2`, whose window
//! the first whole tree is sent in pieces for, and everything said from
//! here on is said by desktop-reader(8) in readerd's voice:
//!
//! - the window's first button as it shows, and the reader's own Tab to
//!   a heading by its level and a list by how many items it holds;
//! - the slider that the program's focus comes to, by its range, since
//!   the program wrote no value; the reader's Equal and Minus reach the
//!   program as increment and decrement, which moves the slider by its
//!   step, and the new value is said;
//! - a row of the list by its place in the whole list, "37 of
//!   1,000,000", of which the program sent the rows in view; the
//!   reader's C chooses the first of its commands, its Enter runs it
//!   through the program, which says that it is done, and C chooses the
//!   next;
//! - a button by its description, and the reader's E, which the button
//!   cannot take, as not available.
//!
//! The program ends with Escape, the terminal's shell ends, the desktop
//! with it, and nothing was said of an error at her console.

use super::super::*;
use super::desktop_reader::{MACHINE, said, said_alone};
use super::desktop_terminal::{DISKS, alice_signs_in_to_the_terminal};
use super::desktop_windows::{REST, point};

/// The test.
pub const CASE: Case = Case {
    name: "dukui-reader-v2",
    about: "version 2 of the accessibility protocol in the desktop's screen reader (ADRs 1020, 1021): a test window that describes itself in version 2 sends its first tree in pieces, and the reader says a heading by its level, a list by its count, a slider by its range, a row by its place in a list of a million and a button by its description; the reader's Equal and Minus reach the program as increment and decrement and the slider's new value is said, and the reader's C and Enter run a command of a row through the program",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep speech reader-log",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: dukui_reader_v2,
    disks: DISKS,
    second: None,
};

/// The test window's program, which describes its window in version 2.
const TEST_WINDOW: &str = "/system/tests/posix/window-test access v2";

/// What the program logs when the reader's key reaches it: the slider
/// is the thing of the number 9, the row with commands the thing 136.
const INCREMENTED: &str = "window-test: step asked-increment-9.";
const DECREMENTED: &str = "window-test: step asked-decrement-9.";
const RUN_PIN: &str = "window-test: step asked-run-136-task.pin.";

fn dukui_reader_v2(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_signs_in_to_the_terminal(vm, case)?;
    vm.expect_anywhere(
        "readerd: speaking with eSpeak NG's en voice at 175 words a minute, for the kernel flag speech",
    )?;
    vm.skip_output();
    answer_prompt(vm, "$", "clear; desktop terminal; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;
    said(vm, " - Terminal, window")?;
    said(vm, ", terminal")?;
    point(vm, REST)?;

    // The window as it shows: its first button has the program's
    // focus. The first tree is longer than a piece, and the program
    // says that it went in several.
    vm.type_text(&format!("{TEST_WINDOW}\n"))?;
    let window = said(vm, "Reader test, ")?;
    if !window.ends_with(", window") {
        return Err(format!("the test window is said as `{window}`"));
    }
    said_alone(vm, "Save, button")?;
    vm.expect_anywhere("window-test: step pieces-")?;
    vm.expect_anywhere("window-test: step described.")?;

    // The reader's own Tab walks the window without moving the
    // program's focus: a heading by its level, a list by its count.
    vm.press(&["caps_lock-tab"])?;
    said_alone(vm, "Cancel, button")?;
    vm.press(&["caps_lock-tab"])?;
    said_alone(vm, "Your files, heading level 2")?;
    vm.press(&["caps_lock-tab"])?;
    said_alone(vm, "Files, list, 1,000,000 items")?;

    // The program's focus comes to the slider, which is said by its
    // range. The reader's Equal and Minus reach the program, which
    // moves the slider by its step and sends it again, and the reader
    // says the value it has then.
    vm.press(&["tab"])?;
    said_alone(vm, "Volume, slider, 40")?;
    vm.press(&["caps_lock-equal"])?;
    vm.expect_anywhere(INCREMENTED)?;
    said_alone(vm, "45")?;
    vm.press(&["caps_lock-minus"])?;
    vm.expect_anywhere(DECREMENTED)?;
    said_alone(vm, "40")?;

    // A row of the list of a million, of which the program sent the
    // rows in view, is said by its place in the whole list. The
    // reader's C chooses its first command and Enter runs it through
    // the program, instead of pressing the row; C chooses the next.
    vm.press(&["tab"])?;
    said_alone(vm, "Pay rent, 37 of 1,000,000")?;
    vm.press(&["caps_lock-c"])?;
    said_alone(vm, "Pin, command, 1 of 2")?;
    vm.press(&["caps_lock-ret"])?;
    vm.expect_anywhere(RUN_PIN)?;
    said_alone(vm, "Pin done")?;
    vm.press(&["caps_lock-c"])?;
    said_alone(vm, "Share, command, 2 of 2")?;

    // A button has its description after its name, and cannot be
    // expanded.
    vm.press(&["tab"])?;
    said_alone(vm, "Delete, button, Moves the file to the bin")?;
    vm.press(&["caps_lock-e"])?;
    said_alone(vm, "Not available")?;

    // Escape ends the program: the terminal has the keyboard, and its
    // shell the next line.
    vm.press(&["esc"])?;
    vm.expect_ahead("window-test: passed")?;
    said(vm, " - Terminal, window")?;
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")
}
