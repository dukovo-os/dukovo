// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of the card's NVM, which EERD reads one at a time.

use radix_hw::Mmio;
use radix_nic::{Delay, wait_for};

const EERD: usize = 0x1_0014;
const EERD_START: u32 = 1 << 0;
const EERD_DONE: u32 = 1 << 1;
const EERD_US: u32 = 10_000;

/// The word at `offset`, if the card gives it.
pub(super) fn word(regs: &Mmio, offset: u16, delay: &mut Delay<'_>) -> Option<u16> {
    regs.write32(EERD, (u32::from(offset) << 2) | EERD_START);
    let mut value = 0;
    let done = wait_for(delay, EERD_US, 5, || {
        value = regs.read32(EERD);
        value & EERD_DONE != 0
    });
    done.then_some((value >> 16) as u16)
}
