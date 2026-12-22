// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The X550EM's commands to its firmware, written to its buffer and started
//! through HICR: the token that shares the X553's MDIO bus, what the X553's
//! 1000BASE-T PHY is told, which only the firmware talks to, and a word of
//! the NVM.

use radix_hw::Mmio;
use radix_nic::{Delay, wait_for};

use super::sync::{HOST_SEMAPHORE, NVM_SEMAPHORE, Semaphores};
use crate::shared;

const HICR: usize = 0x1_5f00;
const BUFFER: usize = 0x1_5800;
const FWSTS: usize = 0x1_5f0c;
/// HICR's bits: the interface is on, a command is waiting, and the answer is
/// good.
const HICR_EN: u32 = 1 << 0;
const HICR_C: u32 = 1 << 1;
const HICR_SV: u32 = 1 << 2;
/// FWSTS's note that the firmware was reset, cleared by writing it.
const FWSTS_FWRI: u32 = 1 << 9;
const COMMAND_US: u32 = 500_000;

/// The commands, and the checksum every one carries.
const PHY_ACTIVITY: u32 = 5;
const PHY_TOKEN: u32 = 0xa;
const READ_NVM: u32 = 0x31;
const CHECKSUM: u32 = 0xff << 24;
/// An answer's status.
const DONE: u32 = 1;
const BUSY: u32 = 0x80;
/// The token's wait, and how many times it is asked for: 5 s in all.
const TOKEN_STEP_US: u32 = 5_000;
const TOKEN_TRIES: u32 = 1_000;

/// The PHY activity that sets the link up, and its bits: 10, 100 and
/// 1000 Mb/s, the highest of them, by negotiation.
const SETUP_LINK: u32 = 2;
const SPEEDS: u32 = 0x7;
const HIGHEST: u32 = 1 << 19;
const NEGOTIATE: u32 = 1 << 22;
const ACTIVITY_TRIES: u32 = 50;

/// Runs the command in `words`, whose answer takes its place. False if the
/// interface is off or the firmware does not answer.
fn run(regs: &Mmio, at: Semaphores, words: &mut [u32], delay: &mut Delay<'_>) -> bool {
    let hicr = regs.read32(HICR);
    if hicr & HICR_EN == 0 || !at.take(regs, HOST_SEMAPHORE, delay) {
        return false;
    }
    shared::update(regs, FWSTS, FWSTS_FWRI, 0);
    for (n, &word) in words.iter().enumerate() {
        regs.write32(BUFFER + 4 * n, word);
    }
    regs.write32(HICR, hicr | HICR_C);
    let answered = wait_for(delay, COMMAND_US, 10, || regs.read32(HICR) & HICR_C == 0)
        && regs.read32(HICR) & HICR_SV != 0;
    if answered {
        for (n, word) in words.iter_mut().enumerate() {
            *word = regs.read32(BUFFER + 4 * n);
        }
    }
    at.give(regs, HOST_SEMAPHORE, delay);
    answered
}

/// An answer's status, in the third byte of its header.
fn status(header: u32) -> u32 {
    (header >> 16) & 0xff
}

/// Asks the firmware for the token of the port's MDIO bus, waiting while the
/// firmware has it. The PHY's semaphore `mask` is taken with it, and held if
/// this returns true.
pub(super) fn take_token(
    regs: &Mmio,
    at: Semaphores,
    mask: u32,
    port: usize,
    delay: &mut Delay<'_>,
) -> bool {
    for _ in 0..TOKEN_TRIES {
        if !at.take(regs, mask, delay) {
            return false;
        }
        let mut words = [PHY_TOKEN | (2 << 8) | CHECKSUM, port as u32];
        let ran = run(regs, at, &mut words, delay);
        if ran && status(words[0]) == DONE {
            return true;
        }
        at.give(regs, mask, delay);
        if !ran || status(words[0]) != BUSY {
            return false;
        }
        delay(TOKEN_STEP_US);
    }
    false
}

/// Gives the token and the semaphore back.
pub(super) fn give_token(
    regs: &Mmio,
    at: Semaphores,
    mask: u32,
    port: usize,
    delay: &mut Delay<'_>,
) {
    let mut words = [PHY_TOKEN | (2 << 8) | CHECKSUM, port as u32 | (1 << 8)];
    run(regs, at, &mut words, delay);
    at.give(regs, mask, delay);
}

/// Has the firmware's PHY of `port` negotiate every speed it has.
pub(super) fn negotiate(
    regs: &Mmio,
    at: Semaphores,
    mask: u32,
    port: usize,
    delay: &mut Delay<'_>,
) -> bool {
    if !at.take(regs, mask, delay) {
        return false;
    }
    let mut done = false;
    for _ in 0..ACTIVITY_TRIES {
        // The header, the port and activity, then four words, big-endian.
        let mut words = [
            PHY_ACTIVITY | (20 << 8) | CHECKSUM,
            port as u32 | (SETUP_LINK << 16),
            (SPEEDS | HIGHEST | NEGOTIATE).to_be(),
            0,
            0,
            0,
        ];
        if !run(regs, at, &mut words, delay) {
            break;
        }
        if status(words[0]) == DONE {
            done = true;
            break;
        }
        delay(20);
    }
    at.give(regs, mask, delay);
    done
}

/// The NVM's word at `offset`, which on these cards the firmware reads.
pub(super) fn nvm_word(
    regs: &Mmio,
    at: Semaphores,
    offset: u16,
    delay: &mut Delay<'_>,
) -> Option<u16> {
    if !at.take(regs, NVM_SEMAPHORE, delay) {
        return None;
    }
    // The address in bytes and the length, big-endian; the word comes back
    // in the fourth.
    let mut words = [
        READ_NVM | (6 << 16) | CHECKSUM,
        (u32::from(offset) * 2).to_be(),
        u32::from(2u16.to_be()),
        0,
    ];
    let ran = run(regs, at, &mut words, delay);
    at.give(regs, NVM_SEMAPHORE, delay);
    ran.then_some(words[3] as u16)
}
