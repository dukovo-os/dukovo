// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's screen reader (ADRs 0880 to 0885). The computer
//! starts with the kernel flag *speech*, so readerd speaks, and with
//! *reader-log* logs each thing it says, which the case follows. Alice
//! signs in at the console, where the consoles' reader reads to her,
//! and starts the desktop with the terminal. The window
//! server finds a reader on and starts the desktop's own,
//! desktop-reader(8); everything said from here on is said by it,
//! through the window server and consoled, in readerd's voice:
//!
//! - the terminal's window as it takes the keyboard, and its screen;
//! - a command's output, a line at a time, as on a console, and with
//!   the reader keys the line above the prompt and which window it is;
//! - a window of another program, `window-test access`, which says what
//!   it holds: its first button as it shows, the next by Tab, and the
//!   button pressed by the reader's Enter. The reader's own Tab walks
//!   on through a list to a protected field, whose name is said and
//!   whose value is never in the log;
//! - the window server's own: the row of the list of windows that
//!   Alt+Tab chooses, the window menu and its rows, *maximized* and
//!   *restored*, and a notification, once as it comes and again with
//!   the reader's N;
//! - a window of the same program run as root with `elevate`, which
//!   asks for her password in the terminal's tab: the question is
//!   said, the password is not, and the window is an administrator's;
//! - consoled's own menu after Ctrl+Alt+Delete, said as trusted, over
//!   the desktop.
//!
//! The terminal's shell ends, the desktop with it, and nothing was
//! said of an error at her console.

use super::super::*;
use super::desktop_terminal::{DISKS, alice_signs_in_to_the_terminal};
use super::desktop_windows::{REST, point};

/// The machine's graphics card with its tablet, a keyboard of the
/// card's whose keys the case holds down one by one, and the sound
/// card readerd plays on.
const CARD: &str = "gpu0";
pub(super) const MACHINE: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-device",
    "virtio-keyboard-pci,display=gpu0",
    "-audiodev",
    "none,id=snd0",
    "-device",
    "virtio-sound-pci,audiodev=snd0",
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-reader",
    about: "the desktop's screen reader (ADRs 0880 to 0885): with the kernel flag speech, the window server starts desktop-reader in alice's desktop, and readerd says what it reads: the terminal's window, a command's output and the reader keys' review of it; a test window's buttons by Tab, one pressed by the reader's Enter, and a protected field whose value is never said; the list of windows, the window menu, maximized and restored, and a notification; an elevated window as an administrator's, after elevate's password at the system's own prompt; consoled's own menu after Ctrl+Alt+Delete, as trusted",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep speech reader-log",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: desktop_reader,
    disks: DISKS,
    second: None,
};

/// What readerd's log starts each thing it says with.
pub(super) const SAYS: &str = "readerd: says: ";

/// The test window's program, and what its protected field holds
/// (`window-test`'s `SECRET`).
const TEST_WINDOW: &str = "/system/tests/posix/window-test access";
const SECRET: &str = "never-said-8841";

/// Alice's password, which is typed at the console's sign-in and into
/// the terminal for `elevate`.
const PASSWORD: &str = "queen of hearts";

/// Waits until readerd says something with `words` in it, and gives
/// all it said then.
pub(super) fn said(vm: &mut Vm, words: &str) -> Result<String, String> {
    loop {
        let waited = |error| format!("the reader did not say `{words}`: {error}");
        vm.expect(SAYS).map_err(waited)?;
        let from = vm.cursor;
        vm.expect("\n").map_err(waited)?;
        let line = vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_owned();
        if line.contains(words) {
            return Ok(line);
        }
    }
}

/// Waits until readerd says `words` and nothing else.
pub(super) fn said_alone(vm: &mut Vm, words: &str) -> Result<(), String> {
    vm.expect(&format!("{SAYS}{words}\n"))
        .map_err(|error| format!("the reader did not say `{words}` alone: {error}"))
}

/// Holds down, or lets go of, `key` on the card's keyboard.
fn hold(vm: &mut Vm, key: &str, down: bool) -> Result<(), String> {
    vm.keys_on(CARD, &[key], down)?;
    std::thread::sleep(Duration::from_millis(40));
    Ok(())
}

fn desktop_reader(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_signs_in_to_the_terminal(vm, case)?;
    vm.expect_anywhere(
        "readerd: speaking with eSpeak NG's en voice at 175 words a minute, for the kernel flag speech",
    )?;
    vm.skip_output();
    answer_prompt(vm, "$", "clear; desktop terminal; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;

    // The terminal's window as it takes the keyboard, and then what in
    // it has the keyboard: the screen of its tab.
    said(vm, " - Terminal, window")?;
    said(vm, ", terminal")?;
    point(vm, REST)?;

    // A command's output, a line at a time; the line above the prompt
    // and which window this is, by the reader keys, which the shell
    // sees nothing of.
    vm.type_text("echo said-$((6 * 7))\n")?;
    said_alone(vm, "said-42")?;
    vm.press(&["caps_lock-up"])?;
    said_alone(vm, "said-42")?;
    vm.press(&["caps_lock-t"])?;
    said(vm, " - Terminal, window")?;

    // A window that says what it holds: the first button has the
    // program's focus as it shows, and Tab moves that.
    vm.type_text(&format!("{TEST_WINDOW}\n"))?;
    let window = said(vm, "Reader test, ")?;
    if !window.ends_with(", window") {
        return Err(format!("the test window is said as `{window}`"));
    }
    said_alone(vm, "Save, button")?;
    vm.expect_anywhere("window-test: step described.")?;
    vm.press(&["tab"])?;
    said_alone(vm, "Cancel, button")?;
    // The reader's Enter presses what the reader is on, through the
    // program, which answers with words to say.
    vm.press(&["caps_lock-ret"])?;
    said_alone(vm, "Cancel pressed")?;
    vm.expect_anywhere("window-test: step asked-press-3.")?;
    // The reader's own Tab walks the window without moving the
    // program's focus, and asks the program to have each thing in
    // sight.
    vm.press(&["caps_lock-tab"])?;
    said_alone(vm, "Files, list")?;
    vm.expect_anywhere("window-test: step asked-show-4.")?;
    vm.press(&["caps_lock-tab"])?;
    said_alone(vm, "a.txt, 1 of 2")?;
    vm.press(&["caps_lock-tab", "caps_lock-tab"])?;
    // A protected field is named, and what it holds is not said, by
    // its line read again either.
    said_alone(vm, "Passphrase, edit, protected")?;
    vm.press(&["caps_lock-l"])?;
    said_alone(vm, "Passphrase, edit, protected")?;
    vm.press(&["caps_lock-tab"])?;
    said_alone(vm, "bottom")?;

    // The window server's own. Alt held and Tab: the row of the list
    // that is chosen, the terminal's; Alt let go, and its window has
    // the keyboard.
    hold(vm, "alt", true)?;
    hold(vm, "tab", true)?;
    hold(vm, "tab", false)?;
    let row = said(vm, " - Terminal")?;
    if !row.ends_with(" of 2") {
        return Err(format!("the list of windows' row is said as `{row}`"));
    }
    hold(vm, "alt", false)?;
    said(vm, " - Terminal, window")?;
    // The window menu, the first of its rows that can be chosen, and
    // the menu closed.
    vm.press(&["alt-spc"])?;
    said_alone(vm, "Window menu, menu")?;
    vm.press(&["down"])?;
    said(vm, " of ")?;
    vm.press(&["esc"])?;
    // What a key of the window manager did to the window.
    vm.press(&["meta_l-up"])?;
    said_alone(vm, "maximized")?;
    vm.press(&["meta_l-down"])?;
    said_alone(vm, "restored")?;
    // Back in the test window, Escape ends its program: the terminal
    // has the keyboard, and its shell the next line.
    vm.press(&["alt-tab"])?;
    said(vm, "Reader test, ")?;
    vm.press(&["esc"])?;
    vm.expect_ahead("window-test: passed")?;
    said(vm, " - Terminal, window")?;

    // A notification, said once as it comes, and again when asked for.
    // The words typed are not the words said.
    vm.type_text("notify-send -t 0 backup-$((6 * 7)) copied\n")?;
    said_alone(vm, "Notification from notify-send: backup-42. copied")?;
    vm.press(&["caps_lock-n"])?;
    said_alone(vm, "Notification from notify-send: backup-42. copied")?;

    // The same program as root. elevate's password is asked for at the
    // system's own prompt: the desktop says so, the secure key puts the
    // console in front, where consoled speaks as trusted, and what she
    // types is not said. The window is said to be an administrator's.
    vm.type_text(&format!("elevate {TEST_WINDOW}\n"))?;
    said_alone(
        vm,
        "A password is asked for. Press Control Alt Delete to type it at the system's own prompt.",
    )?;
    vm.press(&["ctrl-alt-delete"])?;
    vm.expect(&format!(
        "readerd: says (trusted): Elevate. Password for alice, to run {TEST_WINDOW}."
    ))?;
    answer_prompt(vm, &format!("to run {TEST_WINDOW}:"), PASSWORD)?;
    let window = said(vm, "Reader test, ")?;
    if !window.ends_with(", window, Administrator") {
        return Err(format!("the elevated test window is said as `{window}`"));
    }
    said_alone(vm, "Save, button")?;
    vm.press(&["esc"])?;
    vm.expect_ahead("window-test: passed")?;
    said(vm, " - Terminal, window")?;

    // consoled's own menu over the desktop, after the secure key: said
    // by consoled itself, as trusted.
    vm.press(&["ctrl-alt-delete"])?;
    vm.expect("readerd: says (trusted): Ctrl+Alt+Delete. Enter: sign in. R: restart. P: power off. Esc: back")?;
    vm.press(&["esc"])?;

    // Her shell's end closes the terminal, and the desktop with it.
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])?;
    let log = vm.log();
    for (never, what) in [(SECRET, "what the protected field holds"), (PASSWORD, "her password")] {
        if log.contains(never) {
            return Err(format!("the log has {what}"));
        }
    }
    vm.expect_screen_without("error")
}
