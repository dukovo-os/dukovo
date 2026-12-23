// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which two wires a port's cage is on, and what must be held to use them:
//! the semaphores, and on an X552's second port the multiplexer.

use radix_hw::Mmio;
use radix_nic::Delay;

use super::i2c::{Bus, Pins};
use super::sync::Semaphores;
use crate::shared;

const ESDP: usize = 0x0_0020;
/// The pin that switches an X552's multiplexer to port 1's wires.
const SDP1: u32 = 1 << 1;

#[derive(Clone, Copy)]
pub(super) struct Wires {
    pub pins: &'static Pins,
    pub semaphores: Semaphores,
    pub mask: u32,
    pub multiplexed: bool,
}

impl Wires {
    /// Runs `f` on the wires, held: `None` if they could not be had.
    pub fn hold<T>(
        self,
        regs: &Mmio,
        delay: &mut Delay<'_>,
        f: impl FnOnce(&mut Bus<'_, '_>) -> T,
    ) -> Option<T> {
        if !self.semaphores.take(regs, self.mask, delay) {
            return None;
        }
        if self.multiplexed {
            shared::update(regs, ESDP, SDP1, 0);
        }
        let done = f(&mut Bus::new(regs, self.pins, delay));
        if self.multiplexed {
            shared::update(regs, ESDP, 0, SDP1);
        }
        self.semaphores.give(regs, self.mask, delay);
        Some(done)
    }
}
