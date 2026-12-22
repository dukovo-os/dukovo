// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an 82599 does for a module: the sequence its NVM has for the kind
//! and the port, written to the analog part through CORECTL; the link's mode
//! in AUTOC; the module's rate select and laser, on the card's pins
//! (FreeBSD's `ixgbe_setup_sfp_modules_82599` and
//! `ixgbe_setup_mac_link_multispeed_fiber`).

use radix_hw::Mmio;
use radix_nic::{Delay, wait_for};

use super::sync::{give_semaphore, take_semaphore};
use super::{MAC_CSR_SEMAPHORE, link, nvm, reg};
use crate::shared;

const ESDP: usize = 0x0_0020;
/// The pins: the signal from the fiber lost, the laser off, the rate
/// selected (high for 10 Gb/s), and the last one's direction, out.
const SDP1: u32 = 1 << 1;
const SDP3: u32 = 1 << 3;
const SDP5: u32 = 1 << 5;
const SDP5_DIR: u32 = 1 << 13;
const ANLP1: usize = 0x0_42b0;
const ANLP1_STATE: u32 = 0x000f_0000;
const MMNGC: usize = 0x0_42d0;
/// The management firmware's word that the link is not to be touched.
const MNG_VETO: u32 = 1 << 0;
const CORECTL: usize = 0x1_4f00;
/// AUTOC's link mode, and the modes a module is run in.
const LMS: u32 = 0x7 << 13;
const LMS_1G_NEGOTIATED: u32 = 0x2 << 13;
const LMS_10G_SERIAL: u32 = 0x3 << 13;
const AN_RESTART: u32 = 1 << 12;
/// The NVM's word that says where the sequences' list is.
const SEQUENCES: u16 = 0x2b;
/// What the list calls the modules: a passive cable on port 0, then on port
/// 1; then everything with optics or a limiting cable.
const PASSIVE_ID: u16 = 3;
const OPTICS_ID: u16 = 5;
/// The most entries of the list and words of a sequence that are followed,
/// past which the NVM is not to be believed.
const LIST: u16 = 32;
const WORDS: u16 = 256;

/// How long a change of rate takes a module, a laser to light or go dark,
/// and a link to come up.
const RATE_US: u32 = 40_000;
const DARK_US: u32 = 100;
const LIGHT_US: u32 = 100_000;
const LINK_STEP_US: u32 = 10_000;
const TEN_LINK_US: u32 = 1_000_000;
const ONE_LINK_US: u32 = 500_000;

/// A speed of a fiber.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Speed {
    Ten,
    One,
}

/// AUTOC, which after a reset is as the NVM has it.
pub(super) fn autoc(regs: &Mmio) -> u32 {
    regs.read32(reg::AUTOC)
}

/// The pin that changes when a signal appears or goes.
pub(super) fn signal(regs: &Mmio) -> u32 {
    regs.read32(ESDP) & SDP1
}

pub(super) fn laser_on(regs: &Mmio) {
    shared::update(regs, ESDP, 0, SDP3);
}

/// Sets the port up for a module newly found. An error says what could not
/// be done; the rest is done all the same.
pub(super) fn set_up(
    regs: &Mmio,
    nvm_autoc: u32,
    port: usize,
    passive: bool,
    speed: Speed,
    delay: &mut Delay<'_>,
) -> Result<(), &'static str> {
    let id = if passive { PASSIVE_ID } else { OPTICS_ID } + port as u16;
    let sequence = run_sequence(regs, id, delay);
    set_speed(regs, nvm_autoc, speed, delay);
    flap_laser(regs, delay);
    sequence
}

/// Tries 10 Gb/s and then 1, leaving the one that brought the link up, or
/// 10 if neither did.
pub(super) fn try_speeds(regs: &Mmio, nvm_autoc: u32, delay: &mut Delay<'_>) {
    for (speed, patience) in [(Speed::Ten, TEN_LINK_US), (Speed::One, ONE_LINK_US)] {
        set_speed(regs, nvm_autoc, speed, delay);
        flap_laser(regs, delay);
        if wait_for(delay, patience, LINK_STEP_US, || link(regs).up) {
            return;
        }
    }
    set_speed(regs, nvm_autoc, Speed::Ten, delay);
}

/// Writes the NVM's sequence for the module `id` to the analog part.
fn run_sequence(regs: &Mmio, id: u16, delay: &mut Delay<'_>) -> Result<(), &'static str> {
    const NONE: &str = "the card's NVM has no sequence for it";
    let mut word = |at: u16| nvm::word(regs, at, delay).ok_or("the card's NVM does not read");
    let list = word(SEQUENCES)?;
    if matches!(list, 0 | 0xffff) {
        return Err(NONE);
    }
    let mut data = 0;
    // The list starts after its own first word, two words an entry.
    for entry in 0..LIST {
        let at = list.wrapping_add(1 + 2 * entry);
        let found = word(at)?;
        if found == 0xffff {
            break;
        }
        if found == id {
            data = word(at.wrapping_add(1))?;
            break;
        }
    }
    if matches!(data, 0 | 0xffff) {
        return Err(NONE);
    }
    if !take_semaphore(regs, MAC_CSR_SEMAPHORE, delay) {
        return Err("the firmware keeps the link's registers");
    }
    let written = write_sequence(regs, data, delay);
    give_semaphore(regs, MAC_CSR_SEMAPHORE, delay);
    // Time for the firmware to have the semaphore.
    delay(10_000);
    written
}

/// Writes the words after `start`, up to the one that ends them.
fn write_sequence(regs: &Mmio, start: u16, delay: &mut Delay<'_>) -> Result<(), &'static str> {
    for n in 1..=WORDS {
        let word = nvm::word(regs, start.wrapping_add(n), delay);
        match word.ok_or("the card's NVM does not read")? {
            0xffff => return Ok(()),
            value => {
                regs.write32(CORECTL, u32::from(value));
                let _ = regs.read32(CORECTL);
            }
        }
    }
    Err("the card's NVM has a sequence without an end")
}

/// Has the module's rate select and the link's mode say `speed`, and resets
/// the link's pipeline so that it takes it.
fn set_speed(regs: &Mmio, nvm_autoc: u32, speed: Speed, delay: &mut Delay<'_>) {
    let (rate, mode) = match speed {
        Speed::Ten => (SDP5, LMS_10G_SERIAL),
        Speed::One => (0, LMS_1G_NEGOTIATED),
    };
    shared::update(regs, ESDP, SDP5_DIR | rate, SDP5);
    delay(RATE_US);
    if regs.read32(MMNGC) & MNG_VETO != 0 {
        return;
    }
    let held = take_semaphore(regs, MAC_CSR_SEMAPHORE, delay);
    shared::update(regs, reg::AUTOC2, 0, super::AUTOC2_LINK_DISABLE);
    let autoc = (nvm_autoc & !LMS) | mode | AN_RESTART;
    // Another mode for a moment, which is what restarts the pipeline.
    regs.write32(reg::AUTOC, autoc ^ (0x4 << 13));
    let _ = wait_for(delay, 40_000, 4_000, || regs.read32(ANLP1) & ANLP1_STATE != 0);
    regs.write32(reg::AUTOC, autoc);
    let _ = regs.read32(reg::AUTOC);
    if held {
        give_semaphore(regs, MAC_CSR_SEMAPHORE, delay);
    }
}

/// Turns the laser off and on again, which tells the other end to start
/// over.
fn flap_laser(regs: &Mmio, delay: &mut Delay<'_>) {
    if regs.read32(MMNGC) & MNG_VETO != 0 {
        return;
    }
    shared::update(regs, ESDP, SDP3, 0);
    delay(DARK_US);
    laser_on(regs);
    delay(LIGHT_US);
}
