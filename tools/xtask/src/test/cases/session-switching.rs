// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two people at the graphical sign-in (ADRs 1120 to 1125), and what
//! keeps their sessions when a service under them goes. The first boot
//! sets the machine up as session-sign-in's does, with idle locking and
//! the screens' timeouts off, so that no step here is moved by the
//! clock; the second boot is the test.
//!
//! Alice signs in at her tile, and locks her session with Super+L; its
//! Switch user shows the tiles, and bob signs in at his. On bob's
//! secure screen, which Ctrl+Alt+Delete raises, Switch user locks his
//! session and shows the tiles again, where alice's tile shows her lock
//! screen: Escape goes back to the tiles, and her password unlocks her
//! session. All through, sessiond's log says which session is in front,
//! locked or unlocked.
//!
//! At console 1 alice stops her window server with SIGSTOP, and a file
//! in her home has her session's first program ask sessiond to lock it,
//! as `session lock` does, while the graphical console is in front.
//! The window server cannot give the front back, so sessiond takes it
//! after 500 milliseconds, and the lock screen shows: Ctrl+Alt+F1 from
//! it reaches console 1 only when the front is back with sessiond.
//!
//! sessiond, consoled and authd are restarted in turn. After sessiond
//! restarts, each window server connects again and sessiond takes the
//! session back, locked (the `took back` lines); after consoled and
//! authd restart the sessions stay, which `session list` says, and
//! authd takes them back from the kernel. Alice unlocks hers, and a
//! kill of its keeper ends the session (`ended: keeper`) with a note
//! on the screens. `session end` ends bob's (`ended: forced`).
//!
//! Last, sessiond is stopped with SIGSTOP and Ctrl+Alt+Delete is
//! pressed twice on the graphical console: the second press takes the
//! front from sessiond, which cannot answer, and shows consoled's own
//! menu, with its line for the graphical sign-in.
//!
//! Not checked here: the ninth sign-in's refusal with SES-101, which
//! takes nine accounts with their passwords for little more than the
//! authd test of the limit. The sounds of sessions behind are not
//! muted by this version, so there is nothing to check.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, DISKS, opened, set_up};

/// The test.
pub const CASE: Case = Case {
    name: "session-switching",
    about: "two people at the graphical sign-in (ADRs 1120 to 1125): alice and bob sign in at their tiles; Switch user on the lock screen and on the secure screen shows the tiles, and a tile of a signed-in person shows their lock screen, which Escape leaves and their password unlocks; a window server stopped with SIGSTOP is recalled after 500 ms when its session locks, and the lock screen shows; sessiond, consoled and authd restarted in turn keep the sessions, which sessiond takes back locked; a keeper killed ends its session with a note, and session end ends another; with sessiond stopped, a second Ctrl+Alt+Delete shows consoled's own menu",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: switches }),
};

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    set_up(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])
}

/// Waits, for up to a minute, for alice's prompt at console 1, which
/// asks for her name first when the console began again.
fn alice_at_console(vm: &mut Vm) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let screen = vm.screen()?;
        let (at_prompt, last) = prompt_waits(&screen, "$");
        if at_prompt {
            return Ok(());
        }
        if prompt_waits(&screen, "Name:").0 {
            answer_prompt(vm, "Name:", "alice")?;
            answer_prompt(vm, "Password:", ALICE_PASSWORD)?;
        } else if Instant::now() >= deadline {
            return Err(format!("console 1 shows neither alice's prompt nor a sign-in: {last}"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Waits for sessiond's two `took back` lines, for the sessions `one`
/// and `other` in whichever order the window servers connect.
fn took_back(vm: &mut Vm, one: (u64, &str), other: (u64, &str)) -> Result<(), String> {
    let line = |(number, name): (u64, &str)| {
        format!("sessiond: took back session {number} of {name}, locked")
    };
    let first = vm.expect_first(&[&line(one), &line(other)])?;
    vm.expect(&line(if first == 0 { other } else { one }))
}

/// Says at console 1, which has alice's prompt, that `session list`
/// shows both sessions locked, as sessiond and authd keep them while
/// nobody has unlocked them.
fn both_locked(vm: &mut Vm) -> Result<(), String> {
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; echo \"locked $(elevate session list | grep -c ' locked')\"")?;
    vm.expect_screen(&["locked 2"])
}

fn switches(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("sessiond: the screens show the people")?;
    let (alice, bob) = sign_in_both(vm)?;
    switch_on_the_secure_screen(vm, alice, bob)?;
    stopped_window_server(vm, alice)?;
    restarts(vm, alice, bob)?;
    keeper_killed(vm, alice, bob)?;
    consoled_menu(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Alice signs in at the first tile, locks her session with Super+L and
/// takes Switch user on its lock screen, and bob signs in at the second
/// tile. Returns their sessions' numbers.
fn sign_in_both(vm: &mut Vm) -> Result<(u64, u64), String> {
    // No one has signed in at the screen yet, so the tiles go by name.
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;

    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    // Tab goes from the password field to the Unlock button and on to
    // Switch user (view.rs, `Panel::controls`).
    vm.press(&["tab", "tab", "ret"])?;
    vm.expect("sessiond: the screens show the people")?;
    vm.press(&["right", "ret"])?;
    vm.expect("sessiond: the screens show the panel of bob")?;
    vm.type_text(&format!("{BOB_PASSWORD}\n"))?;
    let bob = opened(vm, "bob")?;
    vm.expect(&format!("sessiond: session {bob} is in front"))?;
    Ok((alice, bob))
}

/// Bob's secure screen: Switch user locks his session and shows the
/// tiles, where bob's is the first now, as he signed in last. Alice's
/// tile shows her lock screen, Escape goes back, and her password
/// unlocks her session.
fn switch_on_the_secure_screen(vm: &mut Vm, alice: u64, bob: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-delete"])?;
    vm.expect("sessiond: the screens show the secure screen of bob")?;
    // The choices are Lock, Switch user, Sign out, Change a password and
    // Cancel, with the focus on the first.
    vm.press(&["down", "ret"])?;
    vm.expect(&format!("sessiond: session {bob} is locked"))?;
    vm.expect("sessiond: the screens show the people")?;
    vm.press(&["right", "ret"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.press(&["esc"])?;
    vm.expect("sessiond: the screens show the people")?;
    vm.press(&["right", "ret"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// From console 1, alice stops her window server and has her session
/// lock in 15 seconds, by a file in her home that its first program
/// looks for, while the graphical console is in front again.
fn stopped_window_server(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    // The keeper's only child is the window server.
    answer_prompt(
        vm,
        "$",
        &format!("clear; elevate sh -c 'kill -STOP $(pgrep -P {alice})'; echo \"stopped $?\""),
    )?;
    vm.expect_screen(&["stopped 0"])?;
    answer_prompt(vm, "$", "( sleep 15; touch ~/ask-lock ) &")?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    // sessiond hears Ctrl+Alt+F1 only when its own screens are in front,
    // which they are once it took the front back from the stopped window
    // server: with the front still there, the prompt below never comes.
    vm.press(&["ctrl-alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; elevate sh -c 'kill -CONT $(pgrep -P {alice})'; echo \"continued $?\""),
    )?;
    vm.expect_screen(&["continued 0"])
}

/// sessiond, consoled and authd restart in turn, from console 1, and
/// the two sessions are there, locked, after each.
fn restarts(vm: &mut Vm, alice: u64, bob: u64) -> Result<(), String> {
    let (one, other) = ((alice, "alice"), (bob, "bob"));
    answer_prompt(vm, "$", "clear; elevate service sessiond restart; echo \"restarted $?\"")?;
    vm.expect_screen(&["restarted 0"])?;
    took_back(vm, one, other)?;
    both_locked(vm)?;

    // consoled's end ends the consoles' shells, so alice signs in again.
    answer_prompt(vm, "$", "clear; elevate service consoled restart")?;
    alice_at_console(vm)?;
    both_locked(vm)?;

    // Not waited for: authd ends the command that asks for its restart.
    answer_prompt(vm, "$", "clear; elevate service authd restart --no-wait")?;
    let kept =
        |(number, name): (u64, &str)| format!("authd: took back screen session {number} of {name}");
    let first = vm.expect_first(&[&kept(one), &kept(other)])?;
    vm.expect(&kept(if first == 0 { other } else { one }))?;
    alice_at_console(vm)?;
    both_locked(vm)
}

/// Alice unlocks her session at the tiles while a command at console 1
/// kills its keeper 30 seconds later: the session ends, and the screens
/// show the note. Then `session end` ends bob's session.
fn keeper_killed(vm: &mut Vm, alice: u64, bob: u64) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!("clear; ( elevate sh -c 'sleep 30; kill -9 {alice}' > /dev/null 2>&1 & )"),
    )?;
    vm.press(&["alt-f7"])?;
    // The typed command stays on console 1's screen until the graphical
    // console is in front. After sessiond restarted nobody is chosen,
    // and bob signed in last, so his tile is the first.
    vm.expect_screen_without("elevate")?;
    vm.press(&["right", "ret"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} ended: keeper"))?;
    vm.expect(
        "sessiond: the screens show the note `Your desktop stopped and could not start again.",
    )?;

    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", &format!("clear; elevate session end {bob}; echo \"ended $?\""))?;
    vm.expect(&format!("sessiond: session {bob} ended: forced"))?;
    vm.expect_screen(&["ended 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo \"left $(elevate session list | grep -c -E 'alice|bob')\"",
    )?;
    vm.expect_screen(&["left 0"])
}

/// With sessiond stopped, the first Ctrl+Alt+Delete on the graphical
/// console is passed to it and never answered, and the second takes the
/// screens back from it and shows consoled's own menu.
fn consoled_menu(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'kill -STOP $(pgrep -x sessiond)'; echo \"frozen $?\"",
    )?;
    vm.expect_screen(&["frozen 0"])?;
    vm.press(&["alt-f7"])?;
    vm.press(&["ctrl-alt-delete"])?;
    // The second press has to come while the first one's raise stands.
    std::thread::sleep(Duration::from_secs(1));
    vm.press(&["ctrl-alt-delete"])?;
    vm.expect_screen(&["G: Graphical sign-in"])?;
    vm.press(&["esc"])?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'kill -CONT $(pgrep -x sessiond)'; echo \"thawed $?\"",
    )?;
    vm.expect_screen(&["thawed 0"])
}
