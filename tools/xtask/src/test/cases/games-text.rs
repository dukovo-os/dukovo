// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander in a terminal, over SSH, where no window can open (ADR 1320).
//! Alice signs in at the console as the owner, installs the game and lets
//! herself in over SSH with a key.
//!
//! In lines (`--plain`), a file of commands is its input: a game of Classic
//! starts, the snake moves, *where* says where the berry is, and *quit*
//! keeps the game. The next line starts it again, with the game as it was
//! left.
//!
//! In the terminal, drawn (`meander` alone, as SSH has no display), the
//! home page has the same game. Enter goes on with it, the snake runs into
//! the wall and the end shows with its score. Escape goes home, `s` shows
//! the statistics and `q` ends the program, with the terminal as it was.

use super::super::*;
use super::games_play::{DISKS, VERSION, installs};
use super::help_session::as_root;

/// The test.
pub const CASE: Case = Case {
    name: "games-text",
    about: "Meander in a terminal over SSH (ADR 1320): with --plain it plays in lines, keeps the game at quit and has it again at the next start; without a display its name alone draws the garden in the terminal, where the same game goes on, ends at the wall with its score, and q gives the terminal back",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: games_text,
    disks: DISKS,
    second: None,
};

/// How alice reaches her own computer from outside.
const OVER_SSH: &str = "ssh -o StrictHostKeyChecking=no localhost";

/// A garden whose berries lie the same way each time.
const SEED: &str = "--seed 7";

fn games_text(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    installs(vm, ["org.dukovo.meander"])?;
    lets_herself_in(vm)?;
    in_lines(vm)?;
    drawn(vm)
}

/// A key of alice's that sshd(8) takes, and the service itself.
fn lets_herself_in(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; cd; mkdir -m 700 -p .ssh; ssh-keygen -q -t ed25519 -N '' -f .ssh/id_ed25519; cp \
         .ssh/id_ed25519.pub .ssh/authorized_keys; chmod 600 .ssh/authorized_keys; echo \"key $?\"",
    )?;
    vm.expect_screen(&["key 0"])?;
    let enable = as_root("service sshd enable > /dev/null");
    answer_prompt(vm, "$", &format!("clear; {enable}; echo \"sshd $?\""))?;
    vm.expect_screen(&["sshd 0"])?;
    answer_prompt(vm, "$", &format!("clear; {OVER_SSH} meander --version; echo \"said $?\""))?;
    vm.expect_screen(&[&format!("meander {VERSION}"), "said 0"])
}

/// In lines, twice: the second time with the game that the first kept.
fn in_lines(vm: &mut Vm) -> Result<(), String> {
    let plays = |lines: &str| {
        format!("clear; printf '{lines}' | {OVER_SSH} meander --plain {SEED}; echo \"plain $?\"")
    };
    answer_prompt(vm, "$", &plays("new classic\\nright\\nwhere\\nquit\\n"))?;
    vm.expect_screen(&[
        "Meander, in lines. Type help for the commands.",
        "The berry is ",
        "The game is kept.",
        "plain 0",
    ])?;
    answer_prompt(vm, "$", &plays("up\\nwhere\\nquit\\n"))?;
    vm.expect_screen(&["The berry is ", "The game is kept.", "plain 0"])?;
    vm.expect_screen_without("There is no game.")
}

/// Drawn, with the same game.
fn drawn(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; {OVER_SSH} -t meander {SEED}; echo \"drawn $?\""))?;
    vm.expect_screen(&["Meander", "Go on, ", "Quit"])?;
    vm.press(&["ret"])?;
    vm.expect_screen(&["Arrows turn"])?;
    // The snake went right and then up, so it is not on its way back.
    vm.press(&["up"])?;
    vm.expect_screen(&["Game over", "Score ", "Enter plays again"])?;
    vm.press(&["esc"])?;
    vm.expect_screen(&["New game"])?;
    vm.press(&["s"])?;
    vm.expect_screen(&["The last games"])?;
    vm.press(&["esc"])?;
    vm.expect_screen(&["New game"])?;
    vm.press(&["q"])?;
    vm.expect_screen(&["drawn 0"])?;
    vm.expect_screen_without("New game")
}
