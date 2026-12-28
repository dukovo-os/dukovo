// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! System monitor's window (monitor(1)). The machine is atlas-settings', and
//! so is the way about it: the screen reader says in the log what the keyboard
//! comes to.
//!
//! - It opens from the Super menu, and its sentence says that a program which
//!   has a whole processor to itself works without a pause.
//! - That program is the first of the list.
//! - "Pause it" has it stand still, as the kernel says, and the sentence says
//!   so. "Go on" lets it go on.

use super::super::*;
use super::atlas_files::keys;
use super::atlas_settings::{comes_to, presses};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::games_play::{MACHINE, said};
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;

/// The test.
pub const CASE: Case = Case {
    name: "system-monitor",
    about: "System monitor, found by what the screen reader says: it opens from the Super menu, its sentence names the program that has a processor to itself, which is the first of the list, and the program is paused and goes on",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // The window and the screen reader run beside a desktop.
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
        script: finds_and_pauses,
    }),
};

/// How long the window measures before the sentence is one of the program and
/// no more of what the desktop did to open it.
const MEASURES: Duration = Duration::from_secs(40);

/// The start of the row of the program that is paused.
const PAUSED: &str = "yes: paused, ";

/// What the reader says of the list while none of its rows is the
/// keyboard's.
const LIST: &str = "Who uses most, list";

/// How long the sentence and the list may take to show what was pressed: two
/// looks, and what the screen reader says of them.
const LOOKS: Duration = Duration::from_secs(5);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn finds_and_pauses(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("yes > /dev/null &\n")?;
    vm.type_text("session reader on\n")?;
    vm.expect_ahead("readerd: speaking with ")?;

    start(vm, alice, "system monitor")?;
    said(vm, "System monitor, window")?;
    std::thread::sleep(MEASURES);
    // The list is one stop of the keyboard's, and an arrow goes to its first
    // row.
    comes_to(vm, "tab", LIST)?;
    comes_to(vm, "down", "yes: ")?;
    says(vm, "yes works without a pause")?;
    shot(vm, "monitor-busy")?;

    presses(vm, "Pause it")?;
    std::thread::sleep(LOOKS);
    comes_to(vm, "tab", "Go on, button")?;
    says(vm, "yes is paused")?;
    shot(vm, "monitor-paused")?;
    // The row that the keyboard was at is still its own.
    comes_to(vm, "tab", PAUSED)?;
    presses(vm, "Go on")?;
    std::thread::sleep(MEASURES);
    comes_to(vm, "tab", "Pause it, button")?;
    says(vm, "yes works without a pause")?;

    // A pause stays when the window closes, and the next window says so.
    presses(vm, "Pause it")?;
    std::thread::sleep(LOOKS);
    keys(vm, &["alt-f4"])?;
    start(vm, alice, "system monitor")?;
    said(vm, "System monitor, window")?;
    std::thread::sleep(LOOKS);
    comes_to(vm, "tab", "Go on, button")?;
    says(vm, "yes is paused")?;
    keys(vm, &["alt-f4"])?;
    powers_off(vm)
}

/// Keeps a picture of the screen, for the drawings' sake.
fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("{name}.ppm")))
}

/// Has the screen reader go back from what has the keyboard to the sentence,
/// which stands above it, and hears that it is `words`.
fn says(vm: &mut Vm, words: &str) -> Result<(), String> {
    comes_to(vm, "caps_lock-shift-tab", &format!("{words}, heading")).map(drop)
}

#[cfg(test)]
mod tests {
    const WORDS: &str =
        include_str!("../../../../../userspace/programs/monitor/i18n/en-US/main.ftl");
    const LAUNCHER: &str = include_str!("../../../../../userspace/launchers/monitor.toml");

    #[test]
    fn the_test_calls_the_window_and_its_buttons_as_it_does() {
        for line in [
            "app-name = System monitor",
            "monitor-core-by = <b>{ $name }</b> works without a pause",
            "monitor-is-paused = <b>{ $name }</b> is paused",
            "monitor-pause = Pause it",
            "monitor-go-on = Go on",
            "monitor-most = Who uses most",
        ] {
            assert!(WORDS.lines().any(|words| words == line), "{line}");
        }
        assert!(WORDS.contains("monitor-row = { $name }: "));
        assert!(WORDS.contains("monitor-row-paused = { $name }: paused, "));
        assert!(LAUNCHER.lines().any(|line| line == "name = \"System monitor\""));
    }
}
