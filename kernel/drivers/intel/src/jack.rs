// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The jacks of Intel's cards (ADR 0678): their lights, which LEDCTL says
//! what to show, a byte for each of the four a port can have, the same way
//! on the gigabit cards and the 10 gigabit ones.

use radix_hw::Mmio;
use radix_nic::{Error, Light};

/// The bits of each light's byte that say when it is on, and what they are
/// for one that is on or off. Its other bits invert it, as the board wires
/// it, and have it blink.
const MODE: u32 = 0x0f0f_0f0f;
const ON: u32 = 0x0e0e_0e0e;
const OFF: u32 = 0x0f0f_0f0f;
const BLINK: u32 = 0x8080_8080;

/// The jack of a card.
pub struct Jack {
    regs: Mmio,
    /// Where LEDCTL is.
    ledctl: usize,
    /// What it held when the card was set up, from its NVM.
    usual: u32,
}

impl Jack {
    pub(crate) fn new(regs: &Mmio, ledctl: usize) -> Jack {
        Jack { regs: regs.clone(), ledctl, usual: regs.read32(ledctl) }
    }
}

impl radix_nic::Jack for Jack {
    fn light(&mut self, light: Light) -> Result<(), Error> {
        let steady = self.usual & !(MODE | BLINK);
        let value = match light {
            Light::On => steady | ON,
            Light::Off => steady | OFF,
            Light::Usual => self.usual,
        };
        self.regs.write32(self.ledctl, value);
        Ok(())
    }
}
