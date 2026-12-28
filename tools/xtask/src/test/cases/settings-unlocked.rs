// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page of Settings that an administrator unlocks (ADR 1272), and what does
//! not get past that. The machine is atlas-settings', and so is the way about
//! Settings: the screen reader says in the log what the keyboard comes to.
//!
//! - Settings that alice starts from the desktop runs in a domain and a POSIX
//!   session of its own. A program of hers in a terminal cannot stop it.
//! - Its page Date and time opens locked. Escape at the trusted prompt leaves
//!   it so, and her password unlocks it. The clock is then taken off the
//!   network and put on it again with no question for either, each by a job
//!   and a line of the audit log of its own.
//! - The page is locked again as she goes to another page and comes back, by
//!   its button, and as the screen locks.
//! - Settings that she starts in a terminal has no page unlocked, and the
//!   prompt asks about each change.
//!
//! Not checked here: the five minutes, the presses in another window and those
//! that are used twice, a program that takes the place of another, and a
//! window server or an authd that starts again, which the tests of authd and
//! windowd check.

use super::super::*;
use super::atlas_files::{SHOWS, comes_up, keys, on_the_disk};
use super::atlas_settings::{comes_to, finds, presses};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::games_play::{MACHINE, said};
use super::session_prompts::{CARD_SHOWS, next_terminal};
use super::session_sign_in::{ALICE_PASSWORD, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "settings-unlocked",
    about: "a page of Settings that an administrator unlocks (ADR 1272), found by what the screen reader says: Settings from the desktop runs apart, and a program of alice's cannot stop it; on Date and time Escape at the trusted prompt unlocks nothing, and her password lets the clock be taken off the network and put on it again with no question, each with a line in the audit log; another page, the page's Lock now and the lock screen lock it; Settings from a terminal has each change asked about",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // Settings, the screen reader and the prompt with its password check run
    // beside a desktop.
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: super::atlas_files::DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep reader-log",
        before: nothing_between,
        script: unlocks,
    }),
};

/// The buttons that unlock and lock a page, and the tick of the clock.
const UNLOCK: &str = "Change these settings...";
const LOCK: &str = "Lock now";
const NETWORK: &str = "Set the clock over the network";

/// Keeps a picture of the screen, for the drawings' sake.
fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("{name}.ppm")))
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn unlocks(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("session reader on\n")?;
    vm.expect_ahead("readerd: speaking with ")?;

    comes_up(vm, |vm| start(vm, alice, "settings"))?;
    runs_apart(vm)?;
    finds(vm, NETWORK)?;
    is_unlocked(vm, alice)?;
    is_locked_again(vm, alice)?;
    keys(vm, &["alt-f4"])?;
    from_a_terminal(vm, alice)?;
    powers_off(vm)
}

/// How many prompts the screens have shown.
fn prompts(vm: &Vm) -> usize {
    vm.log().matches("sessiond: the screens show the prompt of session").count()
}

/// Answers the prompt that comes up: with alice's password, or with Escape.
fn answers(vm: &mut Vm, alice: u64, yes: bool) -> Result<(), String> {
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    std::thread::sleep(CARD_SHOWS);
    shot(vm, if yes { "unlock-question" } else { "unlock-question-no" })?;
    if yes {
        vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    } else {
        vm.press(&["esc"])?;
    }
    // authd may say what came of it before the session is in front.
    vm.expect_ahead(&format!("sessiond: session {alice} is in front"))
}

/// Settings is where no other program of alice's can signal it.
fn runs_apart(vm: &mut Vm) -> Result<(), String> {
    let settings = "/processes/$(pgrep -x settings)/status";
    on_the_disk(vm, "domain", "true", &format!("grep '^domain:' {settings}"))?;
    vm.expect("people/=system-alice")?;
    // Its number is that of its POSIX session too.
    let own = "[ $(ps -o sid= -p $(pgrep -x settings)) = $(pgrep -x settings) ]";
    on_the_disk(vm, "own session", own, "true")?;
    on_the_disk(vm, "not stopped", "! kill -STOP $(pgrep -x settings)", "true")
}

/// Unlocks the page, which is in front.
fn unlock(vm: &mut Vm, alice: u64) -> Result<(), String> {
    presses(vm, UNLOCK)?;
    answers(vm, alice, true)?;
    vm.expect("authd: alice unlocked the page date-and-time (password typed) for settings, ")
}

/// Has the clock's tick, which is `was`, changed on the page that is unlocked.
fn changes(vm: &mut Vm, was: &str) -> Result<(), String> {
    comes_to(vm, "tab", &format!("{NETWORK}, check box, {was}"))?;
    vm.press(&["spc"])?;
    vm.expect("authd: alice allowed a change of settings (the page date-and-time is unlocked): ")?;
    vm.expect("authd: alice's change of settings, process ")?;
    vm.expect(" is done")?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// One yes stands for both changes, and a no for none.
fn is_unlocked(vm: &mut Vm, alice: u64) -> Result<(), String> {
    presses(vm, UNLOCK)?;
    answers(vm, alice, false)?;
    unlock(vm, alice)?;
    std::thread::sleep(SHOWS);
    shot(vm, "page-unlocked")?;
    let before = prompts(vm);
    changes(vm, "checked")?;
    let status = |service: &str| format!("timedatectl | grep -q 'NTP service: {service}'");
    on_the_disk(vm, "off", &status("inactive"), "true")?;
    changes(vm, "not checked")?;
    on_the_disk(vm, "on", &status("active"), "true")?;
    if prompts(vm) != before {
        return Err("a change on the unlocked page was asked about".into());
    }
    Ok(())
}

/// Waits until authd says that the page is locked, because of `why`.
fn is_locked(vm: &mut Vm, why: &str) -> Result<(), String> {
    vm.expect("authd: the page date-and-time of settings, process ")?;
    vm.expect(&format!(" is locked again: {why}"))?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Another page, the button and the lock screen each lock it, and coming back
/// unlocks nothing.
fn is_locked_again(vm: &mut Vm, alice: u64) -> Result<(), String> {
    finds(vm, "Show icons on the desktop")?;
    is_locked(vm, "it was given back")?;
    finds(vm, NETWORK)?;
    unlock(vm, alice)?;
    presses(vm, LOCK)?;
    is_locked(vm, "it was given back")?;

    unlock(vm, alice)?;
    vm.press(&["meta_l-l"])?;
    vm.expect_ahead(&format!("sessiond: session {alice} is locked"))?;
    vm.expect_ahead(" is locked again: the session locked")?;
    std::thread::sleep(CARD_SHOWS);
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    std::thread::sleep(SHOWS);
    // It shows that it is locked, by the button that unlocks it.
    comes_to(vm, "tab", &format!("{UNLOCK}, button"))?;
    shot(vm, "page-locked")?;
    Ok(())
}

/// Whoever starts a program chooses how it runs, so this one gets no lease.
fn from_a_terminal(vm: &mut Vm, alice: u64) -> Result<(), String> {
    comes_up(vm, |vm| vm.type_text("settings date-and-time &\n"))?;
    said(vm, "Settings, window")?;
    let before = prompts(vm);
    presses(vm, UNLOCK)?;
    vm.expect(" has each change asked about: ")?;
    if prompts(vm) != before {
        return Err("a page was to be unlocked for a Settings from a terminal".into());
    }
    comes_to(vm, "tab", &format!("{NETWORK}, check box, checked"))?;
    vm.press(&["spc"])?;
    answers(vm, alice, false)?;
    let on = "timedatectl | grep -q 'NTP service: active'";
    on_the_disk(vm, "still on", on, "true")?;
    keys(vm, &["alt-f4"])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str =
        include_str!("../../../../../userspace/programs/settings/i18n/en-US/settings.ftl");

    #[test]
    fn the_test_calls_the_controls_as_settings_does() {
        for name in [UNLOCK, LOCK, NETWORK, "Show icons on the desktop"] {
            let says = |line: &str| line.split_once(" = ").is_some_and(|(_, said)| said == name);
            assert!(SETTINGS.lines().any(says), "{name}");
        }
    }
}
