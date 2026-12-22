// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The semaphores that share a card between its two ports' drivers and its
//! firmware: a bit of SW_FW_SYNC for each thing shared, which is changed
//! only with SWSM's and the register's own semaphores held.

use radix_hw::Mmio;
use radix_nic::wait_for;

use crate::shared;

/// Where the two semaphore registers are.
#[derive(Clone, Copy)]
pub(super) struct Semaphores {
    swsm: usize,
    sync: usize,
}

/// On the 82599, X540, X550 and X552.
pub(super) const SEMAPHORES: Semaphores = Semaphores { swsm: 0x1_0140, sync: 0x1_0160 };
/// The X553 moved them.
pub(super) const X553_SEMAPHORES: Semaphores = Semaphores { swsm: 0x1_5f70, sync: 0x1_5f78 };

/// Each port's PHY's bit in SW_FW_SYNC, which its module's two wires go
/// under too.
pub(super) const PHY_SEMAPHORES: [u32; 2] = [0x02, 0x04];
/// The link's registers (AUTOC).
pub(super) const MAC_CSR_SEMAPHORE: u32 = 0x08;
/// The host interface's, which the firmware does not take.
pub(super) const HOST_SEMAPHORE: u32 = 0x400;
/// The NVM's.
pub(super) const NVM_SEMAPHORE: u32 = 0x01;
/// The X550EM's cages: both PHYs' and both I2C bits, as the two ports may
/// share the wires.
pub(super) const SHARED_I2C_SEMAPHORE: u32 = 0x1806;

/// SWSM's semaphore between drivers, and SW_FW_SYNC's between software
/// and the firmware.
const SWSM_SMBI: u32 = 1 << 0;
const SW_FW_REGSMP: u32 = 1 << 31;

const SEMAPHORE_US: u32 = 10_000;

/// The firmware's bits for the resources in `mask`: 5 bits above the
/// driver's for the NVM, the PHYs and the link, 2 above for I2C.
fn firmwares(mask: u32) -> u32 {
    ((mask & 0x1f) << 5) | ((mask & 0x1800) << 2)
}

impl Semaphores {
    /// Takes the semaphores that guard SW_FW_SYNC: software's, which reading
    /// SWSM sets, then the register's own, which reading SW_FW_SYNC sets.
    fn guard(self, regs: &Mmio, delay: &mut dyn FnMut(u32)) -> bool {
        if !wait_for(delay, SEMAPHORE_US, 50, || regs.read32(self.swsm) & SWSM_SMBI == 0) {
            return false;
        }
        let had = wait_for(delay, SEMAPHORE_US, 50, || regs.read32(self.sync) & SW_FW_REGSMP == 0);
        if !had {
            shared::update(regs, self.swsm, 0, SWSM_SMBI);
        }
        had
    }

    fn unguard(self, regs: &Mmio) {
        shared::update(regs, self.sync, 0, SW_FW_REGSMP);
        shared::update(regs, self.swsm, 0, SWSM_SMBI);
    }

    /// Takes `mask`'s resources from the firmware: whether they were had.
    pub(super) fn take(self, regs: &Mmio, mask: u32, delay: &mut dyn FnMut(u32)) -> bool {
        for _ in 0..200 {
            if !self.guard(regs, delay) {
                return false;
            }
            let sync = regs.read32(self.sync);
            if sync & (mask | firmwares(mask)) == 0 {
                regs.write32(self.sync, sync | mask);
                self.unguard(regs);
                return true;
            }
            self.unguard(regs);
            delay(5_000);
        }
        false
    }

    /// Gives `mask`'s resources back to the firmware.
    pub(super) fn give(self, regs: &Mmio, mask: u32, delay: &mut dyn FnMut(u32)) {
        let had = self.guard(regs, delay);
        shared::update(regs, self.sync, 0, mask);
        if had {
            self.unguard(regs);
        }
    }
}
