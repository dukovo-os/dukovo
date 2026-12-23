// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A desktop that ends or hangs is started again, and takes no window with
//! it (ADR 1201). The first boot sets the machine up as desktop-start's
//! does.
//!
//! In the second boot alice signs in, and Ctrl+Alt+T opens a terminal. At
//! console 1 an administrator ends desktopd: her window server says so,
//! starts another, and the terminal's window is where it was with the
//! same shell in it. The administrator stops the second one without ending
//! it. It answers no more, so the window server ends it and starts a
//! third, which it asks to do without the pictures that may have ended
//! the two before it. The Super menu of the third starts a second
//! terminal.
//!
//! What a person sees and can do in the time between, and what becomes of
//! a desktopd that ends again and again, is the window server's own tests'.

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, drawn, prepare_untouched, start};
use super::desktop_terminal::window_shows;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::{rest_of_line, terminal};
use super::session_sign_in::{DISKS, powers_off};
use super::session_switching::alice_at_console;

/// The test.
pub const CASE: Case = Case {
    name: "desktop-restart",
    about: "a desktop that ends or hangs is started again and takes no window with it (ADR 1201): alice signs in at the screen and opens a terminal; desktopd, ended by an administrator, is started again, and the terminal's window is there with the same shell; the next one, stopped without being ended, answers no more and is ended by the window server, which starts the third without the pictures that may have ended two; its Super menu starts a second terminal",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: comes_back }),
};

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn comes_back(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, first) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;
    let before = shell(vm)?;

    signaled(vm, "KILL", first)?;
    vm.expect("desktopd ended: ")?;
    let (second, plain) = drawn(vm, Some(first))?;
    if plain {
        return Err("a desktopd that ended once is started without its pictures".to_owned());
    }
    window_shows(vm)?;
    let after = shell(vm)?;
    if after != before {
        return Err(format!("the terminal's shell was process {before} and is process {after}"));
    }

    signaled(vm, "STOP", second)?;
    vm.expect("desktopd does not answer, and is killed")?;
    let (_, plain) = drawn(vm, Some(second))?;
    if !plain {
        return Err("a desktopd is started with its pictures after two have ended".to_owned());
    }
    start(vm, alice, "term")?;

    powers_off(vm)
}

/// The process of the shell in the terminal that has the keyboard.
fn shell(vm: &mut Vm) -> Result<String, String> {
    vm.type_text("logger the-shell-is $$\n")?;
    vm.expect("alice: the-shell-is ")?;
    rest_of_line(vm)
}

/// Sends desktopd, the process `desktopd`, `signal` as an administrator at
/// console 1, and goes back to alice's desktop.
fn signaled(vm: &mut Vm, signal: &str, desktopd: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(vm, "$", &format!("clear; elevate kill -{signal} {desktopd}; echo \"sent $?\""))?;
    vm.expect_screen(&["sent 0"])?;
    vm.press(&["alt-f7"])
}
