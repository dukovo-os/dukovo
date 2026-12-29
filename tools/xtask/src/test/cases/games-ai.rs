// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An AI client plays two of the catalog's games with what they offer to
//! clients (ADR 1320). The first boot sets the machine up as
//! desktop-start's does, and alice installs Mine Mosaic and Suit Yourself.
//!
//! In the second boot she starts `window-test mcp games` in her terminal,
//! which is one client. It asks for Mine Mosaic, starts a small board,
//! opens the clearing in its middle and sets a flag, each with a card that
//! she answers; a tile that she says no to stays closed, and reading the
//! board has no card. Then it asks for Suit Yourself, deals Klondike, makes
//! a move and takes it back. Both games count as played with help.
//!
//! The games played in windows of their own behind her terminal: once she
//! closes that, the game shows.
//!
//! Not checked here: what the cards say, as the screens are pixels; the
//! games' own tests hold their words.

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::dukui_actions::{ALLOW, REFUSE};
use super::games_play::{DISKS, MACHINE, installs, playing, shown};
use super::session_prompts::{heard, next_terminal, on_the_card};
use super::session_sign_in::powers_off;

/// The test.
pub const CASE: Case = Case {
    name: "games-ai",
    about: "an AI client plays two of the catalog's games through their actions (ADR 1320): in Mine Mosaic it starts a board, opens the clearing in its middle and sets a flag, each with a card that the person answers, a tile that is declined stays closed and the board is read with no card; in Suit Yourself it deals Klondike, makes a move and takes it back; both count as played with help, and their windows are behind the person's",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: plays }),
};

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    installs(vm, ["org.dukovo.mosaic", "org.dukovo.suits"])?;
    powers_off(vm)
}

/// Waits for the client's line that it is about to call `action`, answers
/// the card with `keys`, and waits for the line `then`.
fn asked(vm: &mut Vm, action: &str, keys: &[&str], then: &str) -> Result<(), String> {
    heard(vm, &format!("mcp: asks {action}"))?;
    on_the_card(vm, keys)?;
    heard(vm, &format!("mcp: {then}"))
}

fn plays(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("clear; /system/tests/posix/window-test mcp games &\n")?;
    heard(vm, "mcp: asks for Mine Mosaic")?;
    // The client's card, and the game's.
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    asked(vm, "mosaic.new-game", ALLOW, "has a board")?;
    asked(vm, "mosaic.open", ALLOW, "opened a clearing")?;
    asked(vm, "mosaic.flag", ALLOW, "set a flag")?;
    asked(vm, "mosaic.open", REFUSE, "read the board, which a no left as it was")?;

    heard(vm, "mcp: asks for Suit Yourself")?;
    on_the_card(vm, ALLOW)?;
    asked(vm, "suits.new-game", ALLOW, "has a deal")?;
    asked(vm, "suits.move", ALLOW, "made a move")?;
    asked(vm, "suits.undo", ALLOW, "took it back")?;
    heard(vm, "mcp: played both games")?;

    vm.type_text("exit\n")?;
    shown(vm, "the game that the client played", playing)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
