// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen reader and a braille display from the graphical sign-in on
//! (ADRs 0881, 0882, 1188): what a person who sees no screen hears and
//! feels of it. The first boot sets the machine up as session-sign-in's
//! does, with nothing that the clock does by itself. The second has the
//! kernel flag *speech*, as a stick started with speech has it, and
//! *reader-log*, with which readerd logs each thing it says; nobody turned
//! the reader on at the sign-in. The case follows what is said, not what
//! the screens show:
//!
//! - the people to choose from, alice's sign-in, and, once she is in, the
//!   terminal she opens and what a command prints there;
//! - her lock screen, and nothing of what her terminal prints behind it;
//! - Super+Ctrl+S in her session turns the reader off, after which nothing
//!   is said, and on again, after which her window is;
//! - sessiond, which she has restarted, after her password at a prompt that
//!   is read to her: the people to choose from, and her session once she
//!   has unlocked it;
//! - a braille display that is plugged in shows her terminal's line, and
//!   its routing key moves the shell's cursor; it shows the lock screen's
//!   field while that is there, with the number of characters typed in it,
//!   and her line again after it;
//! - bob, who signs in while her session is behind, hears his own terminal
//!   and nothing of hers, which prints all the while.
//!
//! Neither password is ever said, and hers is not shown on the display.

use super::super::*;
use super::braille::Display;
use super::desktop_braille::{ROUTING, serve_for};
use super::desktop_reader::{SAYS, said, said_alone};
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, DISKS, opened, powers_off, set_up};

/// The machine's graphics card with its tablet, the sound card readerd
/// plays on, and the braille display on its line.
const MACHINE: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-audiodev",
    "none,id=snd0",
    "-device",
    "virtio-sound-pci,audiodev=snd0",
    "-chardev",
    BRAILLE_LINE,
    "-device",
    "usb-braille,bus=xhci.0,chardev=braille,id=display",
];

/// The test.
pub const CASE: Case = Case {
    name: "session-reader",
    about: "the screen reader and a braille display from the graphical sign-in on (ADRs 0881, 0882, 1188): with the kernel flag speech, readerd says the people to choose from and alice's sign-in, then in her session the terminal and a command's output; the lock screen, and nothing her terminal prints behind it; Super+Ctrl+S turns the reader off and on; sessiond restarted from her terminal reads its screens and her session again; a braille display shows her terminal's line, moves the shell's cursor by its routing key, and shows how much is typed in the lock screen's field; bob, who signs in meanwhile, hears his terminal and nothing of hers; no password is said",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep speech reader-log",
        before: nothing_between,
        script: reads,
    }),
};

/// How long what must not be said has to be said all the same.
const SILENCE: Duration = Duration::from_secs(4);

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    set_up(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])
}

fn reads(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let alice = alice_signs_in(vm)?;
    behind_the_lock(vm, alice)?;
    off_and_on(vm)?;
    beyond_sessiond(vm, alice)?;
    let mut display = in_braille(vm, case, alice)?;
    beside_bob(vm, alice, &mut display)?;
    let log = vm.log();
    let all = all_said(&log);
    for password in [ALICE_PASSWORD, BOB_PASSWORD] {
        if let Some(line) = all.iter().find(|line| line.contains(password)) {
            return Err(format!("a password was said: `{line}`"));
        }
    }
    powers_off(vm)
}

/// What readerd says in `log`, each thing on a line.
fn all_said(log: &str) -> Vec<&str> {
    log.lines().filter_map(|line| line.split_once(SAYS)).map(|(_, said)| said).collect()
}

/// That nothing with `words` in it was said since the log was `from` bytes
/// long, nor is in the next moments.
fn never_said(vm: &Vm, from: usize, words: &str) -> Result<(), String> {
    std::thread::sleep(SILENCE);
    let log = vm.log();
    let since = all_said(log.get(from..).unwrap_or_default());
    match since.iter().find(|line| line.contains(words)) {
        Some(line) => Err(format!("`{line}` was said, which was not to be heard")),
        None => Ok(()),
    }
}

/// The sign-in is read to alice though nobody turned the reader on there:
/// it runs for the whole computer. Her terminal is read to her as at a
/// console. Returns her session's number.
fn alice_signs_in(vm: &mut Vm) -> Result<u64, String> {
    vm.expect_anywhere(
        "readerd: speaking with eSpeak NG's en voice at 175 words a minute, for the kernel flag speech",
    )?;
    said(vm, "Choose who signs in")?;
    vm.press(&["ret"])?;
    said(vm, ", account alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    has_a_terminal(vm, "alice")?;
    vm.type_text("echo said-$((6 * 7))\n")?;
    said_alone(vm, "said-42")?;
    Ok(alice)
}

/// Opens a terminal in the session of `name`, which is in front, and has
/// the reader say so. The prompt is short, so that a line fits the braille
/// display's 40 cells.
fn has_a_terminal(vm: &mut Vm, name: &str) -> Result<(), String> {
    vm.press(&["ctrl-alt-t"])?;
    said(vm, " - Terminal, window")?;
    said(vm, ", terminal")?;
    vm.type_text("PS1='% '; logger shell ready\n")?;
    vm.expect(&format!("{name}: shell ready"))
}

/// Alice's lock screen is read, and what her terminal prints meanwhile is
/// not.
fn behind_the_lock(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.type_text("(sleep 8; echo behind-$((6 * 7)); logger printed behind) &\n")?;
    locks(vm, alice)?;
    said(vm, "Locked")?;
    let from = vm.log().len();
    vm.expect("alice: printed behind")?;
    never_said(vm, from, "behind-42")?;
    unlocks(vm, alice)?;
    vm.type_text("echo back-$((6 * 7))\n")?;
    said_alone(vm, "back-42")
}

/// Locks the session `alice`, which is in front.
fn locks(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))
}

/// Unlocks it at its lock screen.
fn unlocks(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// The keys of the reader, in alice's session: off, nothing more is said;
/// on again, her window is.
fn off_and_on(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["meta_l-ctrl-s"])?;
    vm.expect("consoled: the screen reader is turned off")?;
    vm.expect_ahead("spark: readerd (process ")?;
    let from = vm.log().len();
    vm.type_text("echo quiet-$((6 * 7)); logger was quiet\n")?;
    vm.expect("alice: was quiet")?;
    never_said(vm, from, "")?;
    vm.press(&["meta_l-ctrl-s"])?;
    vm.expect("consoled: the screen reader is turned on")?;
    vm.expect("readerd: speaking with ")?;
    said(vm, " - Terminal, window")?;
    Ok(())
}

/// sessiond ends and starts again, as alice asks from her terminal: the
/// prompt for her password is read, then the sign-in of the new sessiond,
/// and her session once she is back in it.
fn beyond_sessiond(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.type_text("elevate service sessiond restart\n")?;
    // The reader may say it before sessiond says that it shows.
    vm.expect_ahead(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    said(vm, "Terminal wants to run a command as administrator")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    said(vm, "Choose who signs in")?;
    vm.expect_anywhere(&format!("sessiond: took back session {alice} of alice, locked"))?;
    vm.press(&["ret"])?;
    said(vm, "Locked")?;
    unlocks(vm, alice)?;
    said(vm, " - Terminal, window")?;
    vm.type_text("clear; echo again-$((6 * 7))\n")?;
    said_alone(vm, "again-42")
}

/// A braille display, plugged in while alice's session is in front: her
/// terminal's line, a routing key that moves the shell's cursor through
/// sessiond, and the lock screen's field while that shows.
fn in_braille(vm: &mut Vm, case: &Case, alice: u64) -> Result<Display, String> {
    let mut display = Display::plug_in(&braille_line(vm.dir(), case.name))?;
    vm.expect_anywhere("consoled: braille display connected")?;
    vm.type_text("logger dukovo-braille")?;
    let shown = display.expect("% logger dukovo-braille")?;
    let d = shown.find("dukovo").ok_or("no dukovo")?;
    display.route(d)?;
    serve_for(&mut display, ROUTING)?;
    vm.type_text("x\n")?;
    vm.expect("alice: xdukovo-braille")?;
    vm.type_text("true felt")?;
    display.expect("% true felt")?;
    locks(vm, alice)?;
    display.expect("assword")?;
    // As many characters as were typed, and none of them.
    vm.type_text(ALICE_PASSWORD)?;
    let field = display.expect(&format!("{} characters", ALICE_PASSWORD.len()))?;
    if field.contains(ALICE_PASSWORD) {
        return Err(format!("the braille display shows the password: {field:?}"));
    }
    vm.press(&["ret"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    display.expect("% true felt")?;
    vm.press(&["ret"])?;
    Ok(display)
}

/// Bob signs in while alice's terminal prints without end behind his
/// session: he hears and feels his own.
fn beside_bob(vm: &mut Vm, alice: u64, display: &mut Display) -> Result<(), String> {
    vm.type_text("clear; while sleep 1; do echo hers-$((6 * 7)); done &\n")?;
    said(vm, "hers-42")?;
    locks(vm, alice)?;
    said(vm, "Locked")?;
    let from = vm.log().len();
    // From the password field to the Unlock button and on to Switch user.
    vm.press(&["tab", "tab", "ret"])?;
    said(vm, "Choose who signs in")?;
    vm.press(&["right", "ret"])?;
    said(vm, ", account bob")?;
    vm.type_text(&format!("{BOB_PASSWORD}\n"))?;
    let bob = opened(vm, "bob")?;
    vm.expect(&format!("sessiond: session {bob} is in front"))?;
    has_a_terminal(vm, "bob")?;
    vm.type_text("echo his-$((6 * 7))\n")?;
    said_alone(vm, "his-42")?;
    vm.type_text("true his")?;
    display.expect("% true his")?;
    never_said(vm, from, "hers-42")
}
