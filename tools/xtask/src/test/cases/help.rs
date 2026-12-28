// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Help, the reader (help(1), ADR 1315). The machine is atlas-settings', and
//! so is the way about it: the screen reader says in the log what the keyboard
//! comes to.
//!
//! - F1 on the page Storage of Settings opens the answer about a full drive,
//!   and F1 in a page without an answer opens settings(1).
//! - Help opens from the Super menu, at its first page. A question typed into
//!   its search finds the answer, which Enter on its link opens.
//! - "Do it" opens the page of Settings that the answer is about.
//! - `man` names a program's own page, curl(1), which Help shows too.

use super::super::*;
use super::atlas_files::{SHOWS, comes_up, keys};
use super::atlas_settings::{comes_to, presses};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::games_play::{MACHINE, said};
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;

/// The test.
pub const CASE: Case = Case {
    name: "help",
    about: "Help, found by what the screen reader says: F1 in Settings opens the answer for the page that shows, and settings(1) where there is none; the Super menu opens Help, whose search takes a question and has its answer first; the answer's button opens the page of Settings; a program's own manual page shows",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // Settings, Help and the screen reader run beside a desktop.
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
        script: helps,
    }),
};

/// What is asked, and the answer that comes first.
const ASKED: &str = "how do i get a deleted file back";
const ANSWER: &str = "Get a deleted file back";

/// The answer for the page Storage.
const OF_STORAGE: &str = "Free room on a drive";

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

fn helps(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("session reader on\n")?;
    vm.expect_ahead("readerd: speaking with ")?;

    for (page, opens) in [("storage", OF_STORAGE), ("taskbar", "settings(1)")] {
        comes_up(vm, |vm| vm.type_text(&format!("settings {page} &\n")))?;
        said(vm, "Settings, window")?;
        vm.press(&["f1"])?;
        said(vm, "Help, window").map_err(|why| format!("F1 on the page {page}: {why}"))?;
        comes_to(vm, "caps_lock-tab", &format!("{opens}, heading"))?;
        shot(vm, &format!("help-f1-{page}"))?;
        // Help goes, then Settings, and the terminal has the keyboard.
        keys(vm, &["alt-f4", "alt-f4"])?;
    }

    start(vm, alice, "help")?;
    said(vm, "Help, window")?;
    std::thread::sleep(SHOWS);
    shot(vm, "help-start")?;
    keys(vm, &["ctrl-f"])?;
    vm.type_text(ASKED)?;
    std::thread::sleep(SHOWS);
    shot(vm, "help-search")?;
    comes_to(vm, "tab", &format!("{ANSWER}, link"))?;
    vm.press(&["ret"])?;
    std::thread::sleep(SHOWS);
    shot(vm, "help-answer")?;
    presses(vm, "Do it")?;
    said(vm, "Settings, window")?;
    keys(vm, &["alt-f4", "alt-f4"])?;

    comes_up(vm, |vm| vm.type_text("/system/commands/help '--page=curl(1)' &\n"))?;
    said(vm, "Help, window")?;
    comes_to(vm, "caps_lock-tab", "curl(1), heading")?;
    shot(vm, "help-curl")?;
    keys(vm, &["alt-f4"])?;
    powers_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELP: &str = include_str!("../../../../../userspace/programs/help/i18n/en-US/main.ftl");
    const DELETED: &str =
        include_str!("../../../../../docs/help/answers/get-a-deleted-file-back.md");
    const FULL: &str = include_str!("../../../../../docs/help/answers/free-room-on-a-disk.md");

    #[test]
    fn the_test_calls_the_answers_and_the_button_as_help_does() {
        assert!(HELP.lines().any(|line| line == "help-do-it = Do it"));
        assert!(DELETED.lines().any(|line| line.strip_prefix("# ") == Some(ANSWER)));
        assert!(FULL.lines().any(|line| line.strip_prefix("# ") == Some(OF_STORAGE)));
    }
}
