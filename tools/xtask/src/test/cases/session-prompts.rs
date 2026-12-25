// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Passwords asked on the secure screen, and root's commands of the
//! screen sessions (ADRs 1123, 1128 and 1130). The first boot sets the
//! machine up as session-sign-in's does, with idle locking and the
//! screens' timeouts off; the second boot is the test.
//!
//! Alice signs in at her tile, and Ctrl+Alt+T opens a terminal in her
//! session, which authd starts as her: its shell's domain is her own,
//! people/alice, and not her window server's. At console 1 root's session
//! follow starts writing the sessions' changes to a file, and a file in
//! alice's home has her session's first program run `elevate`. A program of a
//! screen session has no terminal, so authd asks sessiond for the
//! password: back at the graphical console the prompt opens by itself
//! over her session, and her password answers it, which the elevated
//! command's line in her home shows. Then she locks her session, and a
//! second `elevate` from it waits behind the lock: the lock screen shows
//! and no prompt, until her password unlocks the session, and the prompt
//! opens then.
//!
//! Root's `session start bob` opens bob's session with no password, and
//! alice's, the one in front, locks; bob's comes in front once the
//! graphical console shows. `session end` ends it. The follower's file
//! has the lines of each change.
//!
//! Not checked here, as the screens are pixels: what the prompt draws,
//! the picture under it, the banner of `secure-key = "required"`,
//! confirming the person, and the sign-out sheet, which windowd's and
//! session-screens' host tests draw; and the time-up lock of a managed
//! person, whose hours would have to end during the test, which
//! sessiond's and authd's host tests cover.

use super::super::*;
use super::desktop_terminal::window_shows;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_sign_in::{ALICE_PASSWORD, DISKS, opened, set_up};
use super::session_switching::alice_at_console;

/// The test.
pub const CASE: Case = Case {
    name: "session-prompts",
    about: "passwords asked on the secure screen and root's session commands (ADRs 1123, 1128, 1130): Ctrl+Alt+T in alice's screen session opens a terminal whose shell is in her own domain; elevate in alice's screen session opens the prompt by itself over it, and her password answers it; a second elevate waits behind the lock screen until she unlocks; session start opens bob's session with no password and locks alice's; session end ends it; session follow writes each change",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: prompts }),
};

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    set_up(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])
}

/// Waits until the screens show the people and sessiond hears the keyboard,
/// which inputd may hand out only a moment later: a key before that is lost.
pub(super) fn people_in_front(vm: &mut Vm) -> Result<(), String> {
    vm.expect("sessiond: the screens show the people")?;
    vm.expect_anywhere("sessiond: inputd is back: ")
}

/// Alice signs in at her tile, the first, once the people show after the
/// start: her session's number.
pub(super) fn alice_in_front(vm: &mut Vm) -> Result<u64, String> {
    people_in_front(vm)?;
    alice_signs_in(vm)
}

/// Alice signs in at her tile, which shows: her session's number. The log
/// has no line for the people who show again after a sign-out.
pub(super) fn alice_signs_in(vm: &mut Vm) -> Result<u64, String> {
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    Ok(alice)
}

fn prompts(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let alice = alice_in_front(vm)?;
    terminal(vm, alice)?;

    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    // The follower runs as root, in the background of a shell that ends at
    // once, and writes to a file in alice's home. elevate has no terminal
    // for its input and output, so the command gets no pseudo-terminal of
    // its own, whose end with the shell would hang the follower up
    // (elevate(8)).
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'session follow > /users/alice/follow 2>&1 &' \
         < /dev/null > /dev/null 2>&1; touch ~/ask-elevate; echo \"asked $?\"",
    )?;
    vm.expect_screen(&["asked 0"])?;
    asked_on_the_screens(vm, alice)?;
    waits_behind_the_lock(vm, alice)?;
    started_by_root(vm, alice)?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Ctrl+Alt+T: sessiond has authd start the terminal as alice, and its
/// shell is in her own domain, not in her window server's. Returns the
/// terminal's process.
pub(super) fn terminal(vm: &mut Vm, alice: u64) -> Result<u64, String> {
    vm.press(&["ctrl-alt-t"])?;
    next_terminal(vm, alice)
}

/// The next terminal of alice's session, as [`terminal`] has it. The session
/// of a person who never chose anything begins with one, and a test that
/// goes back to its terminal by the taskbar must have no second.
pub(super) fn next_terminal(vm: &mut Vm, alice: u64) -> Result<u64, String> {
    vm.expect(&format!("sessiond: session {alice} has a new terminal: process "))?;
    let process = rest_of_line(vm)?;
    let process = process.parse().map_err(|_| format!("the terminal is process `{process}`"))?;
    window_shows(vm)?;
    shell_is_hers(vm)?;
    Ok(process)
}

/// Asks the shell of the terminal that has the keyboard for its domain,
/// which is to be alice's own.
pub(super) fn shell_is_hers(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("logger terminal-in \"$(grep '^domain:' /processes/$$/status)\"\n")?;
    vm.expect("alice: terminal-in domain: ")?;
    let domain = rest_of_line(vm)?;
    if domain != "people/alice" {
        return Err(format!("the terminal's shell is in the domain {domain}, not people/alice"));
    }
    Ok(())
}

/// What follows the last match on its line of the log.
pub(super) fn rest_of_line(vm: &mut Vm) -> Result<String, String> {
    let from = vm.cursor;
    vm.expect("\n")?;
    Ok(vm.log().get(from..vm.cursor).unwrap_or_default().trim().to_owned())
}

/// How long a card may take to be on the screen and to take a key once the
/// program that asked for it says so.
pub(super) const CARD_SHOWS: Duration = Duration::from_secs(3);

/// How long each key of a line typed by hand has: longer than the shell
/// takes to draw it, as two characters at once are a paste's to it.
const KEYSTROKE: Duration = Duration::from_millis(250);

/// Waits for `line` in the log, and fails at once where window-test says
/// that it failed, in the tests of the cards that ask about AI clients.
pub(super) fn heard(vm: &mut Vm, line: &str) -> Result<(), String> {
    match vm.expect_first(&[line, "window-test: FAILED"])? {
        0 => Ok(()),
        _ => {
            let failed = rest_of_line(vm)?;
            Err(format!("window-test failed in place of \"{line}\"{failed}"))
        }
    }
}

/// Waits for `start` in the log, and gives the number that ends its line.
pub(super) fn number_after(vm: &mut Vm, start: &str) -> Result<u64, String> {
    heard(vm, start)?;
    let rest = rest_of_line(vm)?;
    rest.parse().map_err(|_| format!("no number after \"{start}\": \"{rest}\""))
}

/// Types `line` a key at a time, as a person does, and Enter.
pub(super) fn by_hand(vm: &mut Vm, line: &str) -> Result<(), String> {
    for key in line.chars().chain(['\n']) {
        vm.type_text(key.encode_utf8(&mut [0; 4]))?;
        std::thread::sleep(KEYSTROKE);
    }
    Ok(())
}

/// Gives the card that shows the keyboard, which is then on the button
/// that says no, and presses `keys` there.
pub(super) fn on_the_card(vm: &mut Vm, keys: &[&str]) -> Result<(), String> {
    std::thread::sleep(CARD_SHOWS);
    for key in ["meta_l-a"].iter().chain(keys) {
        vm.press(&[key])?;
        std::thread::sleep(KEYSTROKE);
    }
    Ok(())
}

/// Back at the graphical console, alice's session is in front and the
/// prompt of its `elevate` opens over it; her password answers it, and
/// the session is in front again.
fn asked_on_the_screens(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!(" of session {alice} answered"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", "clear; echo \"ran $(grep -c ran ~/elevated)\"")?;
    vm.expect_screen(&["ran 1"])
}

/// Super+L locks alice's session, and an `elevate` from it waits: the
/// lock screen shows, and no prompt, until her password unlocks it.
fn waits_behind_the_lock(vm: &mut Vm, alice: u64) -> Result<(), String> {
    // Back at the graphical console her window server is in front again,
    // as it was: nothing is lent anew, so nothing is said.
    vm.press(&["alt-f7"])?;
    std::thread::sleep(Duration::from_secs(2));
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", "clear; touch ~/ask-elevate; echo \"asked $?\"")?;
    vm.expect_screen(&["asked 0"])?;
    // The first program looks for the file once a second, and authd tells
    // sessiond of the prompt at once.
    std::thread::sleep(Duration::from_secs(5));
    vm.press(&["alt-f7"])?;
    std::thread::sleep(Duration::from_secs(3));
    if vm.said("sessiond: the screens show the prompt of session") {
        return Err(format!("a prompt opened over alice's locked session {alice}"));
    }
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!(" of session {alice} answered"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", "clear; echo \"ran $(grep -c ran ~/elevated)\"")?;
    vm.expect_screen(&["ran 2"])
}

/// Root's `session start bob` opens bob's session with no password and
/// locks alice's, the one in front; bob's comes in front at the
/// graphical console, and `session end` ends it. The follower wrote
/// each change.
fn started_by_root(vm: &mut Vm, alice: u64) -> Result<(), String> {
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate session start bob; echo \"start $?\"")?;
    vm.expect_screen(&["screen session ", "start 0"])?;
    let bob = opened(vm, "bob")?;
    vm.expect_anywhere("authd: a screen session for bob starts without a password")?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {bob} is in front"))?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(vm, "$", &format!("clear; elevate session end {bob}; echo \"end $?\""))?;
    vm.expect_screen(&["end 0"])?;
    vm.expect(&format!("sessiond: session {bob} ended: forced"))?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; for line in 'locked {alice}' 'unlocked {alice}' 'front {bob}' 'ended {bob}'; \
             do grep -qx \"$line\" ~/follow && echo \"followed $line\"; done"
        ),
    )?;
    vm.expect_screen(&[
        &format!("followed locked {alice}"),
        &format!("followed unlocked {alice}"),
        &format!("followed front {bob}"),
        &format!("followed ended {bob}"),
    ])
}
