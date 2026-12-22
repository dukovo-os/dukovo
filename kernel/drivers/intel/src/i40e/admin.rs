// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The admin queue: how a driver has the firmware do something, and hears
//! from it.
//!
//! Commands go in a ring of 32-byte descriptors, each with its parameters
//! and, if the command has more, the address of a buffer. One is given at a
//! time and waited for, so all of them share the buffer. The firmware's
//! events come in a ring of their own, each with a buffer.

use radix_hw::{Dma, Mmio, device_barrier};
use radix_nic::{Delay, Error, PAGE, next, wait_for};

use super::reg::{self, Ring};

/// The bytes of a descriptor, and how many each ring has.
const DESCRIPTOR: usize = 32;
const COUNT: usize = 16;
/// The bytes of a buffer: the most that the firmware takes or gives.
pub const BUFFER: usize = 4096;
/// The rings are in one page, one after the other; the buffers after it.
const EVENT_RING: usize = COUNT * DESCRIPTOR;

/// Where a descriptor has what: its flags, which command it is, how many
/// bytes the buffer has, what came of it, and four parameters, of which the
/// last two are the buffer's address if there is one.
const FLAGS: usize = 0;
const COMMAND: usize = 2;
const BYTES: usize = 4;
const RESULT: usize = 6;
const PARAMETERS: usize = 16;

/// A descriptor's flags: the firmware is done with it; its buffer is longer
/// than 512 bytes; the buffer is for the firmware to read; there is one; and
/// no interrupt is wanted.
const DONE: u16 = 1 << 0;
const LARGE: u16 = 1 << 9;
const READ: u16 = 1 << 10;
const HAS_BUFFER: u16 = 1 << 12;
const SILENT: u16 = 1 << 13;
const SMALL_BUFFER: usize = 512;

/// How long the firmware has for a command, and how often it is looked at.
const COMMAND_US: u32 = 250_000;
const STEP_US: u32 = 50;

/// Why a command was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The firmware said no, with this code: one of `errno`'s numbers.
    Refused(u8),
    /// It said nothing in time, or is still at the command before.
    Silent,
    /// The queue is off, as the card was stopped.
    Off,
}

/// The codes that a driver does something about: nothing answered on a bus,
/// and try again.
pub const EIO: u8 = 5;
pub const EAGAIN: u8 = 8;

impl Failure {
    /// The error of a card whose `what` failed.
    pub fn of(self, what: &'static str) -> Error {
        match self {
            Failure::Refused(_) => Error::Device(what),
            Failure::Silent | Failure::Off => Error::Timeout(what),
        }
    }
}

/// A command's parameters, and those the firmware answers with.
pub type Parameters = [u32; 4];

/// The admin queue of a function.
pub struct Admin {
    regs: Mmio,
    memory: Dma,
    /// The next descriptor for a command.
    next: usize,
    /// The next descriptor of an event.
    event: usize,
}

impl Admin {
    /// Sets the queue up, on a function that was reset.
    pub fn new(regs: &Mmio, alloc: &mut dyn FnMut(usize) -> Option<Dma>) -> Result<Admin, Error> {
        let pages = (PAGE + BUFFER * (1 + COUNT)).div_ceil(PAGE);
        let memory = alloc(pages).ok_or(Error::NoMemory)?;
        if memory.len() < pages * PAGE {
            return Err(Error::NoMemory);
        }
        let admin = Admin { regs: regs.clone(), memory, next: 0, event: 0 };
        for index in 0..COUNT {
            admin.give_event(index);
        }
        device_barrier();
        admin.enable(reg::COMMANDS, 0, 0)?;
        admin.enable(reg::EVENTS, EVENT_RING, COUNT - 1)?;
        Ok(admin)
    }

    /// Tells the firmware of the ring `at` in the memory.
    fn enable(&self, ring: Ring, at: usize, tail: usize) -> Result<(), Error> {
        let phys = self.memory.phys() + at as u64;
        self.regs.write32(ring.head, 0);
        self.regs.write32(ring.tail, 0);
        self.regs.write32(ring.low, phys as u32);
        self.regs.write32(ring.high, (phys >> 32) as u32);
        self.regs.write32(ring.len, COUNT as u32 | reg::RING_ENABLE);
        self.regs.write32(ring.tail, tail as u32);
        if self.regs.read32(ring.low) != phys as u32 {
            return Err(Error::Device("its admin queue took no address"));
        }
        Ok(())
    }

    /// Where the buffer of event `index` is; that of commands is before.
    fn event_buffer(index: usize) -> usize {
        PAGE + BUFFER * (1 + index)
    }

    /// Fills in the descriptor of event `index`, for the firmware.
    fn give_event(&self, index: usize) {
        let at = EVENT_RING + index * DESCRIPTOR;
        let buffer = self.memory.phys() + Admin::event_buffer(index) as u64;
        self.memory.write64(at + 8, 0);
        self.memory.write64(at + PARAMETERS, 0);
        self.memory.write32(at + PARAMETERS + 8, (buffer >> 32) as u32);
        self.memory.write32(at + PARAMETERS + 12, buffer as u32);
        // The flags last, with what is beside them.
        let flags = u64::from(HAS_BUFFER | LARGE);
        self.memory.write64(at, flags | ((BUFFER as u64) << (8 * BYTES)));
    }

    /// Whether an event waits, which costs a look at memory.
    pub fn has_event(&self) -> bool {
        self.memory.read16(EVENT_RING + self.event * DESCRIPTOR + FLAGS) & DONE != 0
    }

    /// Lets the events go that wait: whether there was one. All that is
    /// asked for are about the link, which is then asked about.
    pub fn drain_events(&mut self) -> bool {
        // No more than there are, whatever the firmware does meanwhile.
        for drained in 0..COUNT {
            if !self.has_event() {
                return drained > 0;
            }
            self.give_event(self.event);
            device_barrier();
            self.regs.write32(reg::EVENTS.tail, self.event as u32);
            self.event = next(self.event, COUNT);
        }
        true
    }

    /// Whether the firmware is done with every command it was given.
    fn is_idle(&self) -> bool {
        self.regs.read32(reg::COMMANDS.head) == self.next as u32
    }

    /// Has the firmware do `command`, and waits for it: its answer.
    pub fn run(
        &mut self,
        command: u16,
        parameters: Parameters,
        delay: &mut Delay<'_>,
    ) -> Result<Parameters, Failure> {
        self.start(command, parameters, None, delay)
    }

    /// As [`Admin::run`], for a command that takes `data`, of up to
    /// [`BUFFER`] bytes, as well; its last two parameters are not told.
    pub fn give(
        &mut self,
        command: u16,
        parameters: [u32; 2],
        data: &[u8],
        delay: &mut Delay<'_>,
    ) -> Result<Parameters, Failure> {
        let [a, b] = parameters;
        self.start(command, [a, b, 0, 0], Some((data.len(), Some(data))), delay)
    }

    /// As [`Admin::run`], for a command that answers with up to `len` bytes,
    /// at most [`BUFFER`], as well, which [`Admin::answer`] then has.
    pub fn ask(
        &mut self,
        command: u16,
        parameters: [u32; 2],
        len: usize,
        delay: &mut Delay<'_>,
    ) -> Result<Parameters, Failure> {
        let [a, b] = parameters;
        self.start(command, [a, b, 0, 0], Some((len, None)), delay)
    }

    fn start(
        &mut self,
        command: u16,
        mut parameters: Parameters,
        buffer: Option<(usize, Option<&[u8]>)>,
        delay: &mut Delay<'_>,
    ) -> Result<Parameters, Failure> {
        if self.regs.read32(reg::COMMANDS.len) & reg::RING_ENABLE == 0 {
            return Err(Failure::Off);
        }
        // Not while it may still write to the buffer.
        if !self.is_idle() {
            return Err(Failure::Silent);
        }
        let (mut flags, mut bytes) = (SILENT, 0);
        if let Some((len, data)) = buffer {
            debug_assert!(len <= BUFFER);
            bytes = len.min(BUFFER);
            flags |= HAS_BUFFER;
            flags |= if bytes > SMALL_BUFFER { LARGE } else { 0 };
            match data {
                Some(data) => {
                    flags |= READ;
                    self.memory.write(PAGE, &data[..bytes]);
                }
                // Nothing of an earlier answer.
                None => {
                    (0..bytes.next_multiple_of(8))
                        .step_by(8)
                        .for_each(|at| self.memory.write64(PAGE + at, 0));
                }
            }
            let phys = self.memory.phys() + PAGE as u64;
            (parameters[2], parameters[3]) = ((phys >> 32) as u32, phys as u32);
        }
        let at = self.next * DESCRIPTOR;
        for (number, parameter) in parameters.into_iter().enumerate() {
            self.memory.write32(at + PARAMETERS + 4 * number, parameter);
        }
        self.memory.write64(at + 8, 0);
        self.memory.write16(at + COMMAND, command);
        self.memory.write16(at + BYTES, bytes as u16);
        self.memory.write16(at + RESULT, 0);
        self.memory.write16(at + FLAGS, flags);
        self.next = next(self.next, COUNT);
        device_barrier();
        self.regs.write32(reg::COMMANDS.tail, self.next as u32);
        if !wait_for(delay, COMMAND_US, STEP_US, || self.is_idle()) {
            return Err(Failure::Silent);
        }
        device_barrier();
        // Its low byte: the rest is the firmware's own.
        match self.memory.read16(at + RESULT) as u8 {
            0 => {
                Ok(core::array::from_fn(|number| self.memory.read32(at + PARAMETERS + 4 * number)))
            }
            code => Err(Failure::Refused(code)),
        }
    }

    /// The memory with what the last command answered, from its start.
    pub fn answer(&self) -> Answer<'_> {
        Answer(&self.memory)
    }
}

/// What the firmware wrote to the buffer of commands.
pub struct Answer<'a>(&'a Dma);

impl Answer<'_> {
    pub fn byte(&self, at: usize) -> u8 {
        self.0.read8(PAGE + at)
    }

    pub fn half(&self, at: usize) -> u16 {
        self.0.read16(PAGE + at)
    }

    pub fn word(&self, at: usize) -> u32 {
        self.0.read32(PAGE + at)
    }

    pub fn copy(&self, at: usize, out: &mut [u8]) {
        self.0.read(PAGE + at, out);
    }
}

/// Has the firmware look at the rings of a function no longer, for their
/// memory to be given back.
pub fn turn_off(regs: &Mmio) {
    for ring in [reg::COMMANDS, reg::EVENTS] {
        regs.write32(ring.len, 0);
        // It has it before this comes back.
        let _ = regs.read32(ring.len);
    }
}

impl Drop for Admin {
    fn drop(&mut self) {
        turn_off(&self.regs);
    }
}
