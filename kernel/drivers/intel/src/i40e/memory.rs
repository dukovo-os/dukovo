// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The host memory cache: where the X710 keeps what it knows of each queue,
//! its context, in the machine's memory (the datasheet's section 7.9).
//!
//! The function has a memory of its own there, which starts with a context
//! for each transmit queue, followed by one for each receive queue. The card
//! finds it by a table of its pages, which one register names.

use radix_hw::{Dma, Mmio, device_barrier};
use radix_nic::{Error, PAGE};

use super::firmware::Capabilities;
use super::reg;

/// The bytes of a transmit queue's context, and of a receive queue's; and
/// what both kinds' first is aligned to.
const TRANSMIT: usize = 128;
const RECEIVE: usize = 32;
const ALIGNED: usize = 512;

/// The bits of the entry of a page in the table, and of the table in its
/// register: that there is one; and in the second how many entries it has.
const IS_THERE: u64 = 1;
const ENTRIES: usize = PAGE / 8;
const ENTRIES_SHIFT: u32 = 2;
/// Writes the first of the function's tables.
const WRITE: u32 = 1 << 31;

/// A context, whose fields are any bits of it, the lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context<const WORDS: usize>([u64; WORDS]);

impl<const WORDS: usize> Context<WORDS> {
    /// One with these fields: where each starts, how many bits it has, at
    /// most 64, and what is in it.
    pub fn new(fields: &[(usize, u32, u64)]) -> Self {
        let mut words = [0; WORDS];
        for &(at, bits, value) in fields {
            let value = value & (u64::MAX >> (64 - bits));
            let (word, shift) = (at / 64, at % 64);
            words[word] |= value << shift;
            if shift + bits as usize > 64 {
                words[word + 1] |= value >> (64 - shift);
            }
        }
        Context(words)
    }
}

/// The function's memory in the cache.
pub struct Memory {
    /// The table, and then its pages.
    memory: Dma,
    regs: Mmio,
    /// Where the receive queues' contexts are in those pages.
    receive: usize,
}

impl Memory {
    /// Gives the function numbered `number` a memory for the contexts of
    /// every queue that it `has`.
    pub fn new(
        regs: &Mmio,
        number: usize,
        has: &Capabilities,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Memory, Error> {
        let (transmits, receives) = (has.transmit as usize, has.receive as usize);
        let receive = (transmits * TRANSMIT).next_multiple_of(ALIGNED);
        let pages = (receive + receives * RECEIVE).div_ceil(PAGE);
        if pages > ENTRIES {
            return Err(Error::Device("it has more queues than its table"));
        }
        let memory = alloc(1 + pages).ok_or(Error::NoMemory)?;
        if memory.len() < (1 + pages) * PAGE {
            return Err(Error::NoMemory);
        }
        let page = |number: usize| memory.phys() + ((1 + number) * PAGE) as u64;
        for entry in 0..pages {
            memory.write64(entry * 8, page(entry) | IS_THERE);
        }
        device_barrier();
        let memory = Memory { memory, regs: regs.clone(), receive };
        memory.tell(IS_THERE);
        let of_function = |first: usize| first + 4 * number;
        let units = |at: usize| (at / ALIGNED) as u32;
        // After the receive queues' come those of storage over Ethernet, of
        // which there are none.
        let end = units((receive + receives * RECEIVE).next_multiple_of(ALIGNED));
        for (register, value) in [
            (reg::GLHMC_LANTXBASE, 0),
            (reg::GLHMC_LANTXCNT, has.transmit),
            (reg::GLHMC_LANRXBASE, units(receive)),
            (reg::GLHMC_LANRXCNT, has.receive),
            (reg::GLHMC_FCOEDDPBASE, end),
            (reg::GLHMC_FCOEDDPCNT, 0),
            (reg::GLHMC_FCOEFBASE, end),
            (reg::GLHMC_FCOEFCNT, 0),
        ] {
            regs.write32(of_function(register), value);
        }
        Ok(memory)
    }

    /// Tells the card of the table, and that it is there or not.
    fn tell(&self, is_there: u64) {
        let table = self.memory.phys() | ((ENTRIES as u64) << ENTRIES_SHIFT) | is_there;
        self.regs.write32(reg::PFHMC_SDDATAHIGH, (table >> 32) as u32);
        self.regs.write32(reg::PFHMC_SDDATALOW, table as u32);
        self.regs.write32(reg::PFHMC_SDCMD, WRITE);
    }

    /// Sets the context of transmit queue `queue`, which is off.
    pub fn set_transmit(&self, queue: usize, context: Context<16>) {
        self.set(queue * TRANSMIT, context);
    }

    /// Sets the context of receive queue `queue`, which is off.
    pub fn set_receive(&self, queue: usize, context: Context<4>) {
        self.set(self.receive + queue * RECEIVE, context);
    }

    fn set<const WORDS: usize>(&self, at: usize, context: Context<WORDS>) {
        for (number, word) in context.0.into_iter().enumerate() {
            self.memory.write64(PAGE + at + 8 * number, word);
        }
        device_barrier();
    }
}

impl Drop for Memory {
    /// Has the card forget the memory before it is given back, once the
    /// queues are off.
    fn drop(&mut self) {
        self.tell(0);
        let _ = self.regs.read32(reg::PFHMC_SDCMD);
    }
}
