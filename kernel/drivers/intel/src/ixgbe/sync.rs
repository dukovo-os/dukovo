// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The semaphores that share a card between its two ports' drivers and its
//! firmware: a bit of SW_FW_SYNC for each thing shared, which is changed
//! only with SWSM's and the register's own semaphores held.

use radix_hw::Mmio;
use radix_nic::wait_for;

use super::reg;
use crate::shared;

/// SWSM's semaphore between drivers, and SW_FW_SYNC's between software
/// and the firmware; the firmware's bit for a resource is 5 bits above the
/// driver's.
const SWSM_SMBI: u32 = 1 << 0;
const SW_FW_REGSMP: u32 = 1 << 31;

const SEMAPHORE_US: u32 = 10_000;

/// Takes the semaphores that guard SW_FW_SYNC: software's, which reading
/// SWSM sets, then the register's own, which reading SW_FW_SYNC sets.
fn take_hardware_semaphore(regs: &Mmio, delay: &mut dyn FnMut(u32)) -> bool {
    if !wait_for(delay, SEMAPHORE_US, 50, || regs.read32(reg::SWSM) & SWSM_SMBI == 0) {
        return false;
    }
    let had =
        wait_for(delay, SEMAPHORE_US, 50, || regs.read32(reg::SW_FW_SYNC) & SW_FW_REGSMP == 0);
    if !had {
        shared::update(regs, reg::SWSM, 0, SWSM_SMBI);
    }
    had
}

fn give_hardware_semaphore(regs: &Mmio) {
    shared::update(regs, reg::SW_FW_SYNC, 0, SW_FW_REGSMP);
    shared::update(regs, reg::SWSM, 0, SWSM_SMBI);
}

/// Takes `mask`'s resource from the firmware: whether it was had.
pub(super) fn take_semaphore(regs: &Mmio, mask: u32, delay: &mut dyn FnMut(u32)) -> bool {
    for _ in 0..200 {
        if !take_hardware_semaphore(regs, delay) {
            return false;
        }
        let sync = regs.read32(reg::SW_FW_SYNC);
        if sync & (mask | (mask << 5)) == 0 {
            regs.write32(reg::SW_FW_SYNC, sync | mask);
            give_hardware_semaphore(regs);
            return true;
        }
        give_hardware_semaphore(regs);
        delay(5_000);
    }
    false
}

/// Gives `mask`'s resource back to the firmware.
pub(super) fn give_semaphore(regs: &Mmio, mask: u32, delay: &mut dyn FnMut(u32)) {
    let had = take_hardware_semaphore(regs, delay);
    shared::update(regs, reg::SW_FW_SYNC, 0, mask);
    if had {
        give_hardware_semaphore(regs);
    }
}
