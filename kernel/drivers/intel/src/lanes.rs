// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Several receive queues, each a [`Lane`] with an MSI-X vector of its own
//! (ADR 0675), on the families that have them: igb, igc and ixgbe. The
//! registers that spread frames over the queues are in the same places on
//! all three; [`Layout`] is what is not. (The X710 has all of this elsewhere,
//! and only a [`Lane`] in common: `i40e/queues.rs`.)
//!
//! A lane's vector masks itself as the card raises it (EIAM) and clears its
//! cause (EIAC), so that nothing is read or written until the lane has
//! emptied its queue: it then unmasks the vector, and the card raises it at
//! once if a frame came in between. Vector 0 is raised for room to send
//! alone, when the driver asks for that.

use radix_hw::{Dma, Mmio};
use radix_nic::{Error, Spread, Taken, wait_for};

use crate::rings::{Format, Receiver};

/// The registers all three families have where the igb family does.
mod reg {
    pub const RXCSUM: usize = 0x5000;
    pub const MRQC: usize = 0x5818;
    pub const RETA: usize = 0x5c00;
    pub const RSSRK: usize = 0x5c80;
}

/// RXCSUM's bits: check IPv4's checksums, and TCP's and UDP's (ixgbe always
/// does), and give a frame's hash in its descriptor in the place of its
/// checksum, as hashing needs.
const RXCSUM: u32 = (1 << 8) | (1 << 9) | (1 << 13);
/// The fields MRQC has the card hash: the addresses of IPv4 and IPv6, and
/// with them the ports of TCP and of UDP.
const HASHED: u32 = (1 << 16) | (1 << 17) | (1 << 20) | (1 << 21) | (1 << 22) | (1 << 23);
/// The entries of the table the hash picks a queue from. (The X550's has
/// 512, of which it looks at these alone if it is not told of more.)
const TABLE: usize = 128;
/// GPIE's bits: MSI-X with a vector for each cause, the vectors masking
/// themselves (EIAME), and the table's pending bits cleared with them.
const GPIE: u32 = (1 << 4) | (1 << 30) | (1 << 31);
/// The bit in a byte of IVAR that says that the rest of it is a vector.
const IVAR_VALID: u32 = 0x80;
/// A queue's control register, from where its registers start, and the bit
/// in it that says that the queue is on.
const CONTROL: usize = 0x28;
const QUEUE_ENABLE: u32 = 1 << 25;

/// The vector for room to send.
pub const ROOM: u32 = 1 << 0;

/// How long a queue takes to go on or off, and how often it is looked at.
const QUEUE_US: u32 = 10_000;
const STEP_US: u32 = 10;
/// How often a queue that is let go is looked at until it is off: a read of
/// a card's register takes about a microsecond.
pub const OFF_READS: usize = 10_000;

/// Where a family keeps the registers of its queues and vectors, and what
/// is to be in them.
pub struct Layout {
    /// Where the registers of receive queue `n` start.
    pub queue: fn(usize) -> usize,
    /// Receive queue `n`'s SRRCTL, and what it is for a card with several:
    /// a queue without a free descriptor drops its frames, so that it does
    /// not hold up the others.
    pub buffers: (fn(usize) -> usize, u32),
    /// What RXDCTL is for a queue that is on.
    pub control: u32,
    pub format: Format,
    /// How many descriptors a queue is given.
    pub descriptors: usize,
    /// The register of IVAR with receive queue `n`'s vector, counted from
    /// [`Layout::vectors`], and the byte in it.
    pub vector: fn(usize) -> (usize, usize),
    pub vectors: usize,
    /// GPIE, and the family's own bits in it.
    pub interrupts: (usize, u32),
    /// EITR of vector 0, the next vectors' after it, and what is in it.
    pub throttle: (usize, u32),
    /// EIMS, EIAC and EIAM.
    pub unmask: usize,
    pub clear: usize,
    pub mask: usize,
    /// What MRQC is to spread frames by their hash.
    pub spread: u32,
    /// The end of the last register used here.
    pub end: usize,
}

/// One of a card's receive queues, set up and on.
pub struct Lane {
    regs: Mmio,
    receiver: Receiver,
    /// The register that turns its queue off with a 0, and the bit in it
    /// that says that the queue is on.
    control: (usize, u32),
    /// The register that unmasks its vector, and what is written there.
    unmask: (usize, u32),
}

impl Lane {
    /// The lane of `receiver`'s queue, which is on, as its fields say.
    pub fn new(
        regs: &Mmio,
        receiver: Receiver,
        control: (usize, u32),
        unmask: (usize, u32),
    ) -> Lane {
        Lane { regs: regs.clone(), receiver, control, unmask }
    }
}

impl radix_nic::Lane for Lane {
    fn take(&mut self, frame: &mut [u8]) -> Option<Taken> {
        let taken = self.receiver.take(frame);
        if taken.is_none() {
            // Its slots first, so that the next frames find them.
            self.receiver.flush();
            let (at, vector) = self.unmask;
            self.regs.write32(at, vector);
        }
        taken
    }

    fn flush(&mut self) {
        self.receiver.flush();
    }

    fn dropped(&self) -> u64 {
        self.receiver.dropped()
    }
}

impl Drop for Lane {
    /// Has the card write no more to the queue's memory before that is
    /// given back.
    fn drop(&mut self) {
        let (control, on) = self.control;
        self.regs.write32(control, 0);
        let _ = (0..OFF_READS).any(|_| self.regs.read32(control) & on == 0);
    }
}

/// Sets up a lane for each queue `spread` asks for and gives it to `give`,
/// which says whether it had room for it, and has the card spread what it
/// receives over them. The receiver is off, and the vectors stay masked
/// until [`unmask`]. After an error the card is to be stopped.
pub fn open(
    regs: &Mmio,
    layout: &Layout,
    spread: Spread,
    give: &mut dyn FnMut(Lane) -> bool,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut dyn FnMut(u32),
) -> Result<(), Error> {
    if regs.len() < layout.end {
        return Err(Error::Registers);
    }
    // Transmit queue 0's is the second byte of the first register.
    let mut vectors = [0; Spread::MOST];
    vectors[0] = IVAR_VALID << 8;
    for number in 0..spread.lanes() {
        let queue = (layout.queue)(number);
        regs.write32(queue + CONTROL, 0);
        let count = layout.descriptors;
        let mut receiver = Receiver::new(regs, queue, layout.format, count, None, alloc)?;
        let (buffers, value) = layout.buffers;
        regs.write32(buffers(number), value);
        regs.write32(queue + CONTROL, layout.control);
        let is_on = || regs.read32(queue + CONTROL) & QUEUE_ENABLE != 0;
        let on = wait_for(delay, QUEUE_US, STEP_US, is_on);
        receiver.flush();
        let vector = number + 1;
        let (register, byte) = (layout.vector)(number);
        vectors[register] |= (IVAR_VALID | vector as u32) << (8 * byte);
        let (throttle, interval) = layout.throttle;
        regs.write32(throttle + 4 * vector, interval);
        let control = (queue + CONTROL, QUEUE_ENABLE);
        let lane = Lane::new(regs, receiver, control, (layout.unmask, 1 << vector));
        if !on {
            return Err(Error::Timeout("turning a receive queue on"));
        }
        if !give(lane) {
            return Err(Error::NoMemory);
        }
    }
    for (register, value) in spread.table(TABLE).enumerate() {
        regs.write32(reg::RETA + 4 * register, value);
    }
    for (register, value) in spread.key().enumerate() {
        regs.write32(reg::RSSRK + 4 * register, value);
    }
    regs.write32(reg::RXCSUM, RXCSUM);
    regs.write32(reg::MRQC, layout.spread | HASHED);
    let (interrupts, own) = layout.interrupts;
    regs.write32(interrupts, GPIE | own);
    for (register, value) in vectors.into_iter().enumerate().filter(|&(_, value)| value != 0) {
        regs.write32(layout.vectors + 4 * register, value);
    }
    let (throttle, interval) = layout.throttle;
    regs.write32(throttle, interval);
    let all = all(spread);
    regs.write32(layout.clear, all);
    regs.write32(layout.mask, all);
    Ok(())
}

/// The bits of every vector: room to send, and the lanes'.
fn all(spread: Spread) -> u32 {
    (2 << spread.lanes()) - 1
}

/// Has the card raise the lanes' vectors from now on.
pub fn unmask(regs: &Mmio, layout: &Layout, spread: Spread) {
    regs.write32(layout.unmask, all(spread) & !ROOM);
}
