// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The jacks of Intel's cards (ADR 0678): their lights, which LEDCTL says
//! what to show, a byte for each of the four a port can have, the same way
//! on the gigabit cards and the 10 gigabit ones; and what a 10 gigabit
//! port has that is tended ([`Tended`]): the module in a cage, an X552's
//! copper, and an E610's firmware.

use radix_hw::Mmio;
use radix_nic::{Delay, Error, Light, Link, Module};

use crate::ixgbe::{Tended, read_memory};

/// The bits of each light's byte that say when it is on, and what they are
/// for one that is on or off. Its other bits invert it, as the board wires
/// it, and have it blink.
const MODE: u32 = 0x0f0f_0f0f;
const ON: u32 = 0x0e0e_0e0e;
const OFF: u32 = 0x0f0f_0f0f;
const BLINK: u32 = 0x8080_8080;

/// How many looks at a port in a row, about one a second, its firmware may
/// leave unanswered before its link counts as down: nothing else would say
/// that it went, and a bond would send on the port for good.
pub(crate) const UNANSWERED: u8 = 10;

/// The jack of a card.
pub struct Jack {
    regs: Mmio,
    /// Where LEDCTL is, on a card whose lights it tells, and what it held
    /// when the card was set up, from its NVM.
    ledctl: Option<(usize, u32)>,
    tended: Tended,
}

impl Jack {
    /// `None` if the card has nothing of this.
    pub(crate) fn new(regs: &Mmio, ledctl: Option<usize>, tended: &Tended) -> Option<Jack> {
        let ledctl = ledctl.map(|at| (at, regs.read32(at)));
        let jack = Jack { regs: regs.clone(), ledctl, tended: *tended };
        (ledctl.is_some() || radix_nic::Jack::tends(&jack)).then_some(jack)
    }
}

impl radix_nic::Jack for Jack {
    fn light(&mut self, light: Light) -> Result<(), Error> {
        let (ledctl, usual) = self.ledctl.ok_or(Error::Unsupported("its lights"))?;
        let steady = usual & !(MODE | BLINK);
        let value = match light {
            Light::On => steady | ON,
            Light::Off => steady | OFF,
            Light::Usual => usual,
        };
        self.regs.write32(ledctl, value);
        Ok(())
    }

    fn is_cage(&self) -> bool {
        match self.tended {
            Tended::Cage(_) => true,
            Tended::Watch(watch) => watch.cage,
            Tended::Nothing | Tended::Copper(_) => false,
        }
    }

    fn read(
        &mut self,
        device: u8,
        offset: u8,
        out: &mut [u8],
        delay: &mut Delay<'_>,
    ) -> Result<bool, Error> {
        match &self.tended {
            Tended::Cage(cage) => cage.read(&self.regs, device, offset, out, delay),
            Tended::Watch(watch) if watch.cage => {
                read_memory(&self.regs, device, offset, out, delay)
            }
            _ => Err(Error::Unsupported("modules")),
        }
    }

    fn tends(&self) -> bool {
        !matches!(self.tended, Tended::Nothing)
    }

    fn tend(&mut self, delay: &mut Delay<'_>) -> (Option<Link>, Option<Module>) {
        let found = match &mut self.tended {
            Tended::Nothing => None,
            Tended::Cage(cage) => cage.tend(&self.regs, delay),
            Tended::Copper(copper) => {
                copper.tend(&self.regs, delay);
                None
            }
            Tended::Watch(watch) => watch.tend(&self.regs, delay),
        };
        (self.tended.link(), found)
    }
}
