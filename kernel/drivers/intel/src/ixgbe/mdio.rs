// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The MDIO bus of an X550EM (IEEE 802.3 clause 45), through MSCA and MSRWD,
//! to an external PHY: the X557 of 10GBASE-T, or the retimer of an X553's
//! SFP+ cage. Each access is made with the PHY's semaphore held, and on the
//! X553 with the firmware's token too.

use radix_hw::Mmio;
use radix_nic::{Delay, wait_for};

use super::hostif;
use super::sync::{PHY_SEMAPHORES, Semaphores};

const MSCA: usize = 0x0_425c;
const MSRWD: usize = 0x0_4260;
const ADDRESS: u32 = 0;
const WRITE: u32 = 0x0400_0000;
const READ: u32 = 0x0c00_0000;
/// The command's start, which clears once it is done.
const BUSY: u32 = 0x4000_0000;
const COMMAND_US: u32 = 1_000;

/// The PHY's device types: the PMA, autonegotiation, the maker's, and none,
/// which the retimers answer.
pub(super) const PMA: u16 = 1;
pub(super) const AN: u16 = 7;
pub(super) const VENDOR: u16 = 0x1e;
pub(super) const NONE: u16 = 0;

/// A PHY on a port's bus.
#[derive(Clone, Copy)]
pub(super) struct Mdio {
    pub semaphores: Semaphores,
    pub port: usize,
    /// Its address on the bus.
    pub address: u8,
    /// Whether the firmware's token is needed: the X553.
    pub token: bool,
}

impl Mdio {
    /// Runs `f` with the bus held: `None` if it could not be had.
    fn held<T>(
        self,
        regs: &Mmio,
        delay: &mut Delay<'_>,
        f: impl FnOnce(&mut Delay<'_>) -> Option<T>,
    ) -> Option<T> {
        let mask = PHY_SEMAPHORES[self.port];
        let had = if self.token {
            hostif::take_token(regs, self.semaphores, mask, self.port, delay)
        } else {
            self.semaphores.take(regs, mask, delay)
        };
        if !had {
            return None;
        }
        let done = f(delay);
        if self.token {
            hostif::give_token(regs, self.semaphores, mask, self.port, delay);
        } else {
            self.semaphores.give(regs, mask, delay);
        }
        done
    }

    fn command(
        self,
        regs: &Mmio,
        device: u16,
        register: u16,
        op: u32,
        delay: &mut Delay<'_>,
    ) -> bool {
        let command = u32::from(register)
            | (u32::from(device) << 16)
            | (u32::from(self.address) << 21)
            | op
            | BUSY;
        regs.write32(MSCA, command);
        wait_for(delay, COMMAND_US, 10, || regs.read32(MSCA) & BUSY == 0)
    }

    pub fn read(
        self,
        regs: &Mmio,
        device: u16,
        register: u16,
        delay: &mut Delay<'_>,
    ) -> Option<u16> {
        self.held(regs, delay, |delay| {
            let done = self.command(regs, device, register, ADDRESS, delay)
                && self.command(regs, device, register, READ, delay);
            done.then(|| (regs.read32(MSRWD) >> 16) as u16)
        })
    }

    pub fn write(
        self,
        regs: &Mmio,
        device: u16,
        register: u16,
        value: u16,
        delay: &mut Delay<'_>,
    ) -> bool {
        let written = self.held(regs, delay, |delay| {
            if !self.command(regs, device, register, ADDRESS, delay) {
                return None;
            }
            regs.write32(MSRWD, u32::from(value));
            self.command(regs, device, register, WRITE, delay).then_some(())
        });
        written.is_some()
    }
}
