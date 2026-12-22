// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Has an X710's function start from nothing, whatever a boot loader or
//! another system left of it.

use radix_hw::Mmio;
use radix_nic::{Delay, Error, wait_for};

use super::{queues, reg};

/// How long a reset of the whole card takes at most, which another port may
/// have asked for; then the card to load its NVM; and a function's reset.
const CARD_US: u32 = 16_000_000;
const CARD_STEP_US: u32 = 100_000;
const LOAD_US: u32 = 2_000_000;
const LOAD_STEP_US: u32 = 10_000;
const FUNCTION_US: u32 = 200_000;
const FUNCTION_STEP_US: u32 = 1_000;

/// How long the card has to know of transmit queues that go off, and queues
/// to be off.
const KNOWN_US: u32 = 400;
const OFF_US: u32 = 50;

/// The second byte of the firmware's state, if it is in recovery mode: the
/// X710's, and the X722's.
const RECOVERY: [core::ops::RangeInclusive<u8>; 2] = [0x30..=0x33, 0x0b..=0x0c];

/// Whether the firmware runs so little of the card that no more than a new
/// NVM can be given to it.
pub fn is_in_recovery(regs: &Mmio) -> bool {
    let state = (regs.read32(reg::GL_FWSTS) >> 8) as u8;
    RECOVERY.iter().any(|modes| modes.contains(&state))
}

/// Turns off the vectors and the queues that the function has.
pub fn quiet(regs: &Mmio, delay: &mut Delay<'_>) {
    let vectors = ((regs.read32(reg::GLPCI_CNF2) & reg::VECTORS) >> 2) as usize;
    regs.write32(reg::PFINT_ICR0_ENA, 0);
    regs.write32(reg::PFINT_LNKLST0, reg::NO_QUEUE);
    for vector in 0..vectors.saturating_sub(2).min(512) {
        regs.write32(reg::PFINT_DYN_CTLN + 4 * vector, reg::NO_INTERVAL);
        regs.write32(reg::PFINT_LNKLSTN + 4 * vector, reg::NO_QUEUE);
    }
    let has = regs.read32(reg::PFLAN_QALLOC);
    if has & reg::QUEUES_VALID == 0 {
        return;
    }
    let (first, last) = ((has & 0x7ff) as usize, ((has >> 16) & 0x7ff) as usize);
    for queue in first..=last {
        queues::announce(regs, queue, reg::GOES_OFF);
    }
    delay(KNOWN_US);
    for queue in 0..(last + 1).saturating_sub(first) {
        for control in [reg::QINT_TQCTL, reg::QTX_ENA, reg::QINT_RQCTL, reg::QRX_ENA] {
            regs.write32(control + 4 * queue, 0);
        }
    }
    delay(OFF_US);
}

/// Resets the function, once the card is through with any reset of its own.
pub fn function(regs: &Mmio, delay: &mut Delay<'_>) -> Result<(), Error> {
    let is_busy = || regs.read32(reg::GLGEN_RSTAT) & reg::DEVICE_STATE != 0;
    let settles = |delay: &mut Delay<'_>| wait_for(delay, CARD_US, CARD_STEP_US, || !is_busy());
    if !settles(delay) {
        return Err(Error::Timeout("a reset of the whole card"));
    }
    let loaded = || regs.read32(reg::GLNVM_ULD) & reg::LOADED;
    if !wait_for(delay, LOAD_US, LOAD_STEP_US, || loaded() == reg::LOADED) && loaded() == 0 {
        return Err(Error::Timeout("loading its NVM"));
    }
    ask(regs);
    let is_over = || regs.read32(reg::PFGEN_CTRL) & reg::PFSWR == 0;
    let over = wait_for(delay, FUNCTION_US, FUNCTION_STEP_US, || is_over() || is_busy());
    // The whole card may be reset meanwhile, and this with it.
    if over && settles(delay) { Ok(()) } else { Err(Error::Timeout("its reset")) }
}

/// Has the function reset itself.
pub fn ask(regs: &Mmio) {
    regs.write32(reg::PFGEN_CTRL, regs.read32(reg::PFGEN_CTRL) | reg::PFSWR);
}
