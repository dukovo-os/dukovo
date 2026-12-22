// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drivers against simulated cards: registers that act as the
//! datasheets say, and a wire whose frames the tests put in and take
//! out through the descriptors in (fake) DMA memory.

mod beyond;
mod cage;
mod e610;
mod em;
mod i2c;
mod i40e;
mod igb;
mod igc;
mod ixgbe;
mod jack;
mod lanes;
mod pch;
mod wire;
mod x550em;

use radix_hw::{Dma, fake_memory, fake_memory_write};
use radix_nic::PAGE;

/// DMA memory from the host's.
pub fn alloc(pages: usize) -> Option<Dma> {
    Some(Dma::fake(pages * PAGE))
}

/// A delay that only counts.
pub fn no_delay(_us: u32) {}

/// `start` with the kernel's part played: the lanes go to `give`.
pub fn with_resources<T>(
    give: &mut dyn FnMut(crate::Lane) -> bool,
    start: impl FnOnce(crate::Resources<'_>) -> T,
) -> T {
    start(crate::Resources { alloc: &mut alloc, delay: &mut no_delay, lanes: give })
}

pub fn read_mem(phys: u64, len: usize) -> std::vec::Vec<u8> {
    let mut out = std::vec![0u8; len];
    fake_memory(phys, &mut out);
    out
}

pub fn write_mem(phys: u64, data: &[u8]) {
    fake_memory_write(phys, data);
}

pub fn u64_at(phys: u64) -> u64 {
    u64::from_le_bytes(read_mem(phys, 8).try_into().unwrap())
}

#[test]
fn identifies_intel_copper_cards_only() {
    use crate::{Kind, em::Mac, identify};
    assert_eq!(
        identify(0x8086, 0x100e),
        Some(crate::Model { name: "82540EM", kind: Kind::Em(Mac::I82540) })
    );
    assert_eq!(identify(0x8086, 0x10d3).map(|m| m.name), Some("82574L"));
    assert_eq!(identify(0x8086, 0x125c).map(|m| m.name), Some("I226-V"));
    // Fiber, an unknown device, another vendor.
    assert_eq!(identify(0x8086, 0x1011), None);
    assert_eq!(identify(0x8086, 0xffff), None);
    assert_eq!(identify(0x10ec, 0x100e), None);
}

/// The address entry `n` of a card's receive addresses holds, whose low
/// half `read` reads at `ral`, if its Address Valid bit is set.
pub fn entry(read: impl Fn(usize) -> u32, ral: usize) -> Option<[u8; 6]> {
    let (low, high) = (read(ral).to_le_bytes(), read(ral + 4));
    let [a, b, ..] = high.to_le_bytes();
    (high & (1 << 31) != 0).then_some([low[0], low[1], low[2], low[3], a, b])
}

/// `count` locally administered addresses, each its own, as LAN ports'
/// are (ADR 0944).
pub fn macs(count: usize) -> std::vec::Vec<[u8; 6]> {
    (0..count).map(|n| [0x02, 0x42, 0, 0, (n >> 8) as u8, n as u8]).collect()
}
