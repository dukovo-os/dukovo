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
//! From console 1, sessiond and then consoled are restarted. After
//! sessiond restarts, console 1 stays in front, each window server
//! connects again and sessiond takes the session back, locked (the lines
//! saying `took back`). After consoled restarts the sessions stay, as the
//! command `session list` says. Alice unlocks hers at her tile, the
//! command `session end` ends bob's (`ended: forced`). After authd
//! restarts it takes alice's back from the kernel, and ends it too,
//! though its processes are no longer below authd (ADR 1139).
//!
//! Not checked here: the ninth sign-in's refusal with SES-101, which
//! takes nine accounts with their passwords for little more than the
//! authd test of the limit. The sounds of sessions behind are not
//! muted by this version, so there is nothing to check. A window server
//! that stops answering, a keeper that dies and a sessiond that hangs
//! are left to sessiond's and consoled's unit tests: a name grants no
//! signal (ADR 0214), so no program this test can run, root's included,
//! may stop or kill a screen session's processes or sessiond.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, DISKS, opened, set_up};

/// The test.
pub const CASE: Case = Case {
    name: "session-switching",
    about: "two people at the graphical sign-in (ADRs 1120 to 1125): alice and bob sign in at their tiles; Switch user on the lock screen and on the secure screen shows the tiles, and a tile of a signed-in person shows their lock screen, which Escape leaves and their password unlocks; sessiond and consoled restarted in turn keep the sessions, which sessiond takes back locked; alice unlocks hers at her tile, session end ends bob's, and authd restarted takes alice's back and ends it",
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
pub(super) fn alice_at_console(vm: &mut Vm) -> Result<(), String> {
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
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    restarts(vm, alice, bob)?;
    unlocked(vm, alice)?;
    ended(vm, bob)?;
    authd_restarted(vm, alice)?;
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

/// Presses Ctrl+Alt+F1 until console 1 shows its sign-in or a prompt. A
/// press that comes just before consoled lends the graphical console to
/// sessiond is spent on console 1, which already shows, so it is pressed
/// again.
fn back_at_console_1(vm: &mut Vm) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        vm.press(&["ctrl-alt-f1"])?;
        std::thread::sleep(Duration::from_secs(2));
        let screen = vm.screen()?;
        let (at_prompt, last) = prompt_waits(&screen, "$");
        if at_prompt || prompt_waits(&screen, "Name:").0 {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("Ctrl+Alt+F1 does not show console 1: {last}"));
        }
    }
}

/// sessiond and then consoled restart, from console 1, and the two
/// sessions are there, locked, after each.
fn restarts(vm: &mut Vm, alice: u64, bob: u64) -> Result<(), String> {
    let (one, other) = ((alice, "alice"), (bob, "bob"));
    answer_prompt(vm, "$", "clear; elevate service sessiond restart; echo \"restarted $?\"")?;
    vm.expect_screen(&["restarted 0"])?;
    took_back(vm, one, other)?;
    both_locked(vm)?;

    // consoled's end ends the consoles' shells, so alice signs in again,
    // at console 1: a consoled that starts again lends the graphical
    // console to sessiond as at boot.
    answer_prompt(vm, "$", "clear; elevate service consoled restart")?;
    vm.expect_first(&["consoles; tty1 is shown", "consoles; a program has the screens"])?;
    back_at_console_1(vm)?;
    alice_at_console(vm)?;
    both_locked(vm)
}

/// Alice unlocks her session at the tiles, where sessiond shows it
/// locked since it took it back, and goes back to console 1.
fn unlocked(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["alt-f7"])?;
    // The typed command stays on console 1's screen until the graphical
    // console is in front. After sessiond restarted nobody is chosen,
    // and bob signed in last, so his tile is the first.
    vm.expect_screen_without("elevate")?;
    vm.press(&["right", "ret"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)
}

/// `session end` at console 1 ends bob's session.
fn ended(vm: &mut Vm, bob: u64) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; elevate session end {bob}; echo \"ended $?\""))?;
    vm.expect(&format!("sessiond: session {bob} ended: forced"))?;
    vm.expect_screen(&["ended 0"])?;
    answer_prompt(vm, "$", "clear; echo \"left $(elevate session list | grep -c bob)\"")?;
    vm.expect_screen(&["left 0"])
}

/// authd restarts, from console 1, and takes alice's session back from
/// the kernel; `session list` still has it, and `session end` ends it
/// through the kernel's `signal_login`.
fn authd_restarted(vm: &mut Vm, alice: u64) -> Result<(), String> {
    // Not waited for: authd ends the command that asks for its restart.
    answer_prompt(vm, "$", "clear; elevate service authd restart --no-wait")?;
    // The new authd asks for elevate's password at the consoles once
    // consoled has connected again, which it tries every 5 seconds;
    // before that elevate asks in the terminal.
    let lines = [
        format!("authd: took back screen session {alice} of alice"),
        "consoled: asking for passwords on the consoles for authd".to_string(),
    ];
    let first = vm.expect_first(&[&lines[0], &lines[1]])?;
    vm.expect(&lines[1 - first])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; echo \"kept $(elevate session list | grep -c alice)\"")?;
    vm.expect_screen(&["kept 1"])?;
    answer_prompt(vm, "$", &format!("clear; elevate session end {alice}; echo \"ended $?\""))?;
    vm.expect(&format!("sessiond: session {alice} ended: forced"))?;
    vm.expect_screen(&["ended 0"])?;
    answer_prompt(vm, "$", "clear; echo \"left $(elevate session list | grep -c alice)\"")?;
    vm.expect_screen(&["left 0"])?;
    // Every process of the session is gone, though none was below the
    // authd that ended it, and authd does not take it back again.
    let gone = format!(
        "clear; sleep 2; elevate sh -c 'grep -l -x \"login: {alice} screen\" /processes/*/status' \
         | wc -l | sed 's/^/processes /'"
    );
    answer_prompt(vm, "$", &gone)?;
    vm.expect_screen(&["processes 0"])?;
    if vm.said(&format!("authd: took back screen session {alice}")) {
        return Err(format!("authd took back session {alice} again after it ended"));
    }
    Ok(())
}
