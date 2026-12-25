// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop, by the keyboard alone, from signing in to shutting down
//! (ADRs 1200 to 1204, 1207 and 1212). The first boot sets the machine up
//! as session-sign-in's does, and alice installs Rubble Rebound, one of
//! the catalog's games, for herself and removes her windowd.json, so that
//! her session is as a person's who never set anything.
//!
//! In the second boot she signs in at her tile. Her window server starts
//! desktopd, and her session comes in front once desktopd has drawn the
//! desktop. Super opens the Super menu, `term` finds the terminal and
//! Enter starts it: authd starts it, so its shell is in her own domain,
//! people/alice, and not in the window server's. From that shell she can
//! neither stop nor end desktopd, which is in the window server's.
//!
//! The game starts in the same way. Its button is the taskbar's fourth,
//! behind those of Atlas, the terminal and Settings: Super+4 minimizes it
//! and brings it back. The Super menu finds it again, and Shift+F10 has the
//! line that uninstalls it. The dialog asks, Enter says yes, the game's
//! window closes and bundled removes it for her; its data stays, as the
//! dialog said.
//!
//! Then `shut down` in the Super menu asks, and Enter turns the machine
//! off.
//!
//! What the panels look like is their own tests', which compare each with
//! its picture. Here the screen says only whether a window shows.

use super::super::*;
use super::desktop_games::{DISKS, VOLUME, rubble_menu, shown};
use super::desktop_terminal::window_shows;
use super::desktop_windows::CARD_AND_TABLET;
use super::help_session::as_root;
use super::session_prompts::{alice_in_front, rest_of_line, shell_is_hers};
use super::session_sign_in::{prepare, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "desktop-start",
    about: "the desktop by the keyboard alone (ADRs 1200 to 1204, 1207, 1212): alice signs in at the screen, her window server starts desktopd and her session comes in front once the desktop is drawn; the Super menu finds the terminal by its first letters and starts it in her own domain, from which she can neither stop nor end desktopd; it starts a game she installed, whose button on the taskbar minimizes its window and brings it back with Super+4; the line of its menu that uninstalls it asks, closes its window and has bundled remove it, and its data stays; Shut down in the Super menu asks and turns the machine off",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: by_keyboard }),
};

/// How long a panel may take to be on the screen and to have the keyboard
/// after the key that opens it, on a machine without KVM.
pub(super) const PANEL_SHOWS: Duration = Duration::from_secs(3);

/// The game's bundle, and its data under root's folder.
const GAME: &str = "org.dukovo.rubble";
const GAME_DATA: &str = "/users/.app-data/1000/rubble/scores.json";

/// [`prepare`] for a person who never set anything: with no windowd.json,
/// and with neither a time after which the screens turn off nor one before
/// the session locks.
pub(super) fn prepare_untouched(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    answer_prompt(vm, "$", "clear; rm ~/.config/windowd.json ~/ask.sh; echo \"untouched $?\"")?;
    vm.expect_screen(&["untouched 0"])
}

/// A whole first boot that does [`prepare_untouched`] and no more. Without
/// the shutdown at its end the second boot may not find what it wrote.
pub(super) fn boot_untouched(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; bundle install --yes {VOLUME}/{GAME}-1.0.0.dkv | grep installed"),
    )?;
    vm.expect_screen(&[&format!("installed {GAME} 1.0.0, for you")])?;
    powers_off(vm)
}

/// Alice signs in at her tile, and her window server's desktopd draws the
/// desktop: her session's number and desktopd's process.
pub(super) fn alice_has_a_desktop(vm: &mut Vm) -> Result<(u64, u64), String> {
    has_a_desktop(vm, alice_in_front)
}

/// Has alice sign in as `signs_in` does, and waits for her desktop: the
/// numbers of her session and of her desktopd's process.
pub(super) fn has_a_desktop(
    vm: &mut Vm,
    signs_in: fn(&mut Vm) -> Result<u64, String>,
) -> Result<(u64, u64), String> {
    let from = vm.cursor;
    let alice = signs_in(vm)?;
    let front = std::mem::replace(&mut vm.cursor, from);
    let (desktopd, _) = drawn(vm, None)?;
    vm.cursor = vm.cursor.max(front);
    Ok((alice, desktopd))
}

/// Waits until a desktopd that is another process than `before` was
/// started and has drawn the desktop: its process, and whether it was
/// started plain. The log may have a line of the window server's twice.
pub(super) fn drawn(vm: &mut Vm, before: Option<u64>) -> Result<(u64, bool), String> {
    let (process, plain) = loop {
        vm.expect("desktopd is started: process ")?;
        let line = rest_of_line(vm)?;
        let (process, plain) =
            line.strip_suffix(", plain").map_or((&*line, false), |process| (process, true));
        let process = process.parse().map_err(|_| format!("desktopd is process `{line}`"))?;
        if Some(process) != before {
            break (process, plain);
        }
    };
    vm.expect("desktopd drew the desktop within ")?;
    Ok((process, plain))
}

/// Opens the Super menu and types `text` into its search.
pub(super) fn search(vm: &mut Vm, text: &str) -> Result<(), String> {
    vm.press(&["meta_l"])?;
    std::thread::sleep(PANEL_SHOWS);
    vm.type_text(text)?;
    std::thread::sleep(PANEL_SHOWS);
    Ok(())
}

/// Starts the first app that the Super menu finds for `text` in session
/// `alice`.
pub(super) fn start(vm: &mut Vm, alice: u64, text: &str) -> Result<(), String> {
    search(vm, text)?;
    vm.press(&["ret"])?;
    vm.expect(&format!("sessiond: session {alice} has a new app: process "))
}

fn by_keyboard(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, desktopd) = alice_has_a_desktop(vm)?;

    start(vm, alice, "term")?;
    window_shows(vm)?;
    shell_is_hers(vm)?;
    // A stopped desktopd would be ended for it five seconds later, and
    // with the next one the menu below would open still: so what `kill`
    // says counts.
    for signal in ["STOP", "KILL"] {
        vm.type_text(&format!("kill -{signal} {desktopd}; logger kill-{signal} $?\n"))?;
        vm.expect(&format!("alice: kill-{signal} "))?;
        if rest_of_line(vm)? == "0" {
            return Err(format!("a program of alice's could send desktopd SIG{signal}"));
        }
    }

    plays(vm, alice)?;
    uninstalls(vm)?;

    // Enter in the menu asks, and Enter in the dialog says yes.
    search(vm, "shut down")?;
    vm.press(&["ret"])?;
    std::thread::sleep(PANEL_SHOWS);
    vm.press(&["ret"])?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Starts the game from the Super menu; its button minimizes its window
/// and brings it back.
fn plays(vm: &mut Vm, alice: u64) -> Result<(), String> {
    start(vm, alice, "rubble")?;
    shown(vm, "the game's menu", rubble_menu)?;
    vm.press(&["meta_l-4"])?;
    shown(vm, "the terminal, with the game minimized", |image| !rubble_menu(image))?;
    vm.press(&["meta_l-4"])?;
    shown(vm, "the game's menu again", rubble_menu)
}

/// Uninstalls the game, which is open, from its menu in the Super menu.
fn uninstalls(vm: &mut Vm) -> Result<(), String> {
    search(vm, "rubble")?;
    vm.press(&["shift-f10"])?;
    std::thread::sleep(PANEL_SHOWS);
    // The last line is "Edit this menu", and the one before it uninstalls.
    vm.press(&["end"])?;
    vm.press(&["up"])?;
    vm.press(&["ret"])?;
    std::thread::sleep(PANEL_SHOWS);
    vm.press(&["ret"])?;
    vm.expect(&format!(" removed {GAME} 1.0.0 for alice\n"))?;
    shown(vm, "the terminal, with the game gone", |image| !rubble_menu(image))?;

    // The terminal has the keyboard again. The game's data is out of her
    // programs' reach, so she looks for it as an administrator.
    window_shows(vm)?;
    let look = as_root(&format!("test -f {GAME_DATA}"));
    vm.type_text(&format!("{look}; logger the-data-is-there $?\n"))?;
    vm.expect("alice: the-data-is-there 0")
}
