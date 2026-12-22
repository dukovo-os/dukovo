// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the firmware does for a card at boot, for one that is put in, or
//! was reset, while the machine runs.
//!
//! A card that is put in has no addresses. The firmware kept room for it:
//! the port above it passes a window of memory addresses on ([`Windows`]),
//! and [`place`] gives the card's BARs addresses there. The card's
//! functions are the only ones behind that port, so all of the window is
//! theirs.
//!
//! A card whose link was reset has lost its settings. [`Function::save`]
//! keeps those a driver does not make itself, while the card works, and
//! [`Function::restore`] writes them back.

use super::{Address, BAR0, Bar, COMMAND, Function, capability, command};
use crate::pcie::{aer, express, extended};

/// The memory window of a bridge's header (type 1): its first and last
/// megabyte.
const MEMORY_WINDOW: usize = 0x20;
/// The window of prefetchable memory, and the upper halves of its first
/// and last address.
const PREFETCHABLE_WINDOW: usize = 0x24;
const PREFETCHABLE_FIRST_HIGH: usize = 0x28;
const PREFETCHABLE_LAST_HIGH: usize = 0x2c;
/// The BARs a function may have.
const BARS: usize = 6;

/// A range of addresses still free: its first, and the one after its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    next: u64,
    end: u64,
}

impl Window {
    /// The window from `first` to `last`; `None` for one that is shut,
    /// whose last address is before its first.
    fn new(first: u64, last: u64) -> Option<Window> {
        let end = last.checked_add(1)?;
        (first != 0 && first < end).then_some(Window { next: first, end })
    }

    /// Takes `size` bytes, a power of two, on a boundary of their size.
    fn take(&mut self, size: u64) -> Option<u64> {
        let start = self.next.checked_next_multiple_of(size)?;
        let end = start.checked_add(size).filter(|&end| end <= self.end)?;
        self.next = end;
        Some(start)
    }
}

/// The memory addresses a port passes on to the card behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    memory: Option<Window>,
    prefetchable: Option<Window>,
}

impl Windows {
    /// The windows of `port`, a bridge, as its registers have them.
    pub fn of(port: &Function) -> Windows {
        // Each register has the first address's bits 31:20 in the upper 12
        // bits of its low half, and the last one's in those of its high
        // half.
        let bounds = |register: usize| {
            let value = port.read32(register);
            (u64::from(value & 0xfff0) << 16, u64::from(value & 0xfff0_0000) | 0xf_ffff)
        };
        let (first, last) = bounds(MEMORY_WINDOW);
        let memory = Window::new(first, last);
        let (mut first, mut last) = bounds(PREFETCHABLE_WINDOW);
        if port.read32(PREFETCHABLE_WINDOW) & 0xf == 1 {
            first |= u64::from(port.read32(PREFETCHABLE_FIRST_HIGH)) << 32;
            last |= u64::from(port.read32(PREFETCHABLE_LAST_HIGH)) << 32;
        }
        Windows { memory, prefetchable: Window::new(first, last) }
    }

    /// Takes `size` bytes for a BAR that is `prefetchable` or not, and
    /// holds 64-bit addresses (`wide`) or not.
    fn take(&mut self, size: u64, prefetchable: bool, wide: bool) -> Option<u64> {
        let reaches = |window: &Window| wide || window.end <= 1 << 32;
        self.prefetchable
            .as_mut()
            .filter(|window| prefetchable && reaches(window))
            .and_then(|window| window.take(size))
            .or_else(|| self.memory.as_mut()?.take(size))
    }
}

/// A BAR the port's windows have no room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoRoom {
    /// The function it is of.
    pub function: Address,
    /// Its number.
    pub bar: usize,
    /// How many bytes it needs.
    pub size: u64,
}

/// Gives every memory BAR of `functions`, a card's, addresses in the
/// `windows` of the port above it, the largest first, so that none is
/// lost to their boundaries. I/O BARs get none: nothing here uses them.
///
/// # Errors
///
/// The first BAR there is no room for; the card cannot be used then.
pub fn place(functions: &mut [Function], mut windows: Windows) -> Result<(), NoRoom> {
    // What is still to be placed is what is no larger than the one before
    // and comes after it.
    let mut before = (u64::MAX, 0);
    loop {
        let mut largest: Option<(u64, usize)> = None;
        for (at, function) in functions.iter().enumerate() {
            for (index, bar) in function.bars.iter().enumerate() {
                let Some(Bar::Memory { size, .. }) = *bar else { continue };
                let place = at * BARS + index;
                let left = size < before.0 || size == before.0 && place >= before.1;
                if left && largest.is_none_or(|(most, _)| size > most) {
                    largest = Some((size, place));
                }
            }
        }
        let Some((size, place)) = largest else { return Ok(()) };
        before = (size, place + 1);
        let (function, index) = (&mut functions[place / BARS], place % BARS);
        let Some(Bar::Memory { prefetchable, .. }) = function.bars[index] else { continue };
        let wide = function.is_wide(index);
        let no_room = NoRoom { function: function.address, bar: index, size };
        let address = windows.take(size, prefetchable, wide).ok_or(no_room)?;
        function.set_bar(index, address, wide);
        function.bars[index] = Some(Bar::Memory { address, size, prefetchable });
    }
}

/// How many dwords of the header are kept: all of type 0's.
const HEADER: usize = 16;

/// The settings of a function that its reset loses and its driver does not
/// make: its header (command register and BARs), device and link control,
/// and which errors it reports.
#[derive(Clone, Copy, Debug)]
pub struct Saved {
    header: [u32; HEADER],
    /// Device control, link control, device control 2, link control 2.
    express: [u16; 4],
    /// The uncorrectable errors' mask and severity, the correctable ones'
    /// mask.
    errors: [u32; 3],
}

/// The PCI Express capability's registers [`Saved::express`] keeps.
const EXPRESS: [usize; 4] = [express::DEVICE_CONTROL, express::LINK_CONTROL, 0x28, 0x30];
/// The AER capability's registers [`Saved::errors`] keeps.
const ERRORS: [usize; 3] =
    [aer::UNCORRECTABLE_MASK, aer::UNCORRECTABLE_SEVERITY, aer::CORRECTABLE_MASK];

impl Function {
    /// Whether BAR `index` holds 64-bit addresses.
    fn is_wide(&self, index: usize) -> bool {
        (self.read32(BAR0 + 4 * index) >> 1) & 0x3 == 0x2 && index + 1 < BARS
    }

    /// Writes `address` to memory BAR `index`.
    fn set_bar(&self, index: usize, address: u64, wide: bool) {
        self.write32(BAR0 + 4 * index, address as u32);
        if wide {
            self.write32(BAR0 + 4 * index + 4, (address >> 32) as u32);
        }
    }

    /// Whether the function answers: neither all ones, as nothing there
    /// reads, nor the vendor ID of a card that asks to be asked again
    /// (Configuration Request Retry Status; PCIe 6.0, 2.3.1).
    pub fn answers(config: &crate::Mmio) -> bool {
        !matches!(config.read16(super::VENDOR_ID), 0xffff | 0x0001)
    }

    /// Its settings, for [`Function::restore`] to write back after a
    /// reset; `None` if it no longer answers.
    pub fn save(&self) -> Option<Saved> {
        let header = core::array::from_fn(|at| self.read32(4 * at));
        if header[0] == u32::MAX {
            return None;
        }
        let express = self.find_capability(capability::EXPRESS);
        let errors = self.find_extended_capability(extended::AER);
        Some(Saved {
            header,
            express: EXPRESS.map(|at| express.map_or(0, |start| self.read16(start + at))),
            errors: ERRORS.map(|at| errors.map_or(0, |start| self.read32(start + at))),
        })
    }

    /// Whether the function still has the settings `saved` holds: it was
    /// not reset since.
    pub fn keeps(&self, saved: &Saved) -> bool {
        let bars = BAR0 / 4..BAR0 / 4 + BARS;
        self.read32(0) == saved.header[0]
            && self.command() == saved.header[COMMAND / 4] as u16
            && bars.into_iter().all(|at| self.read32(4 * at) == saved.header[at])
    }

    /// Writes back the settings [`Function::save`] kept, if the function
    /// there is still the same kind; returns whether it is.
    pub fn restore(&self, saved: &Saved) -> bool {
        // The IDs, and the class and revision.
        if self.read32(0) != saved.header[0] || self.read32(8) != saved.header[2] {
            return false;
        }
        if let Some(start) = self.find_capability(capability::EXPRESS) {
            for (at, value) in EXPRESS.into_iter().zip(saved.express) {
                self.write16(start + at, value);
            }
        }
        if let Some(start) = self.find_extended_capability(extended::AER) {
            for (at, value) in ERRORS.into_iter().zip(saved.errors) {
                self.write32(start + at, value);
            }
        }
        // The command register last: the BARs move while it decodes none.
        self.set_command(self.command() & !(command::IO | command::MEMORY | command::BUS_MASTER));
        for (at, value) in saved.header.into_iter().enumerate().skip(BAR0 / 4) {
            self.write32(4 * at, value);
        }
        self.write16(COMMAND, saved.header[COMMAND / 4] as u16);
        true
    }
}
