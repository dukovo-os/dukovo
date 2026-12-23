// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Receive and transmit rings of 16-byte descriptors ([`Receiver`] and
//! [`Transmitter`]), each with a [`Slots`] buffer for every descriptor: the
//! legacy descriptors every e1000 and e1000e controller has (8254x Software
//! Developer's Manual, sections 3.2.3 and 3.3.3), the advanced ones of
//! igb's (82576 datasheet, sections 7.1.5 and 7.2.2), whose fields sit
//! elsewhere, or the X710's. [`Format`] is what tells them apart.
//!
//! A receive descriptor is handed to the card with its slot's address;
//! the card writes a frame there and the descriptor's length and status
//! back, done (DD) and end of packet (EOP). The card may fill every
//! descriptor from the head (RDH) up to, not including, the tail (RDT),
//! so the tail starts one short of the ring's end, and a descriptor
//! whose frame has been copied out becomes the new tail. A transmit
//! descriptor carries its slot's address and the frame's length, with
//! the commands to add the frame check sequence and to report status
//! (RS), so the card writes DD back once it has sent it and its slot can
//! be used again. A frame longer than a slot takes several descriptors one
//! after another, the last with EOP. Tails are written once per poll, in
//! `flush`.
//!
//! With all but the legacy ones the card makes the checksums of TCP and
//! UDP, and cuts a long TCP packet into frames (ADR 0674): a descriptor of
//! its own, the context, says before the packet how that is to be done. The
//! card is given the sum of the pseudo-header in the checksum's field,
//! without the length for a packet it cuts, whose frames each have their
//! own.

mod format;

use radix_hw::{Dma, Mmio, device_barrier};
use radix_nic::{
    Error, LARGE, MAX_FRAME, MIN_FRAME, Note, Offloads, PAGE, SLOT, Slots, Taken, Work, next,
};

pub use self::format::Format;
use self::format::{Context, Received};

/// The bytes of a descriptor.
pub const DESCRIPTOR: usize = 16;
/// The most descriptors a packet takes: one for each slot of its bytes, and
/// its context.
const DESCRIPTORS_MOST: usize = LARGE.div_ceil(SLOT) + 1;

/// Where the registers of a card's first receive queue and of its first
/// transmit queue start.
#[derive(Clone, Copy, Debug)]
pub struct Queues {
    pub receive: usize,
    pub transmit: usize,
}

/// The e1000 family's, and igb's.
pub const EM: Queues = Queues { receive: 0x2800, transmit: 0x3800 };

/// A queue's registers, from where they start, the same on every family:
/// where its ring is, in two halves, its length in bytes, its head and its
/// tail.
mod queue {
    pub const BASE_LOW: usize = 0x00;
    pub const BASE_HIGH: usize = 0x04;
    pub const LEN: usize = 0x08;
    pub const HEAD: usize = 0x10;
    pub const TAIL: usize = 0x18;
}

struct Ring {
    descriptors: Dma,
    slots: Slots,
    count: usize,
}

impl Ring {
    fn new(count: usize, alloc: &mut dyn FnMut(usize) -> Option<Dma>) -> Result<Ring, Error> {
        let descriptors = alloc((count * DESCRIPTOR).div_ceil(PAGE)).ok_or(Error::NoMemory)?;
        if descriptors.len() < count * DESCRIPTOR {
            return Err(Error::NoMemory);
        }
        let slots = Slots::new(count, alloc).ok_or(Error::NoMemory)?;
        Ok(Ring { descriptors, slots, count })
    }

    /// The second half of descriptor `index`, where every format has what
    /// the card writes back.
    fn word(&self, index: usize) -> u64 {
        self.descriptors.read64(Ring::at(index) + 8)
    }

    /// Tells the card where the ring is, by the registers of the queue that
    /// start at `queue`: empty, its head and its tail at the start.
    fn tell(&self, queue: usize, write: impl Fn(usize, u32)) {
        let phys = self.descriptors.phys();
        write(queue + queue::BASE_LOW, phys as u32);
        write(queue + queue::BASE_HIGH, (phys >> 32) as u32);
        write(queue + queue::LEN, (self.count * DESCRIPTOR) as u32);
        write(queue + queue::HEAD, 0);
        write(queue + queue::TAIL, 0);
    }

    fn at(index: usize) -> usize {
        index * DESCRIPTOR
    }
}

/// The 82579's write interlock with its management engine ([`pch`]): a
/// register and the bit in it that says the engine holds the bus they
/// share, when a write could be lost; the time; and the registers whose
/// bits turn the receiver and transmitter on, which a tail that did not
/// take turns off.
///
/// [`pch`]: crate::pch
#[derive(Clone, Copy)]
pub struct Interlock {
    pub busy_at: usize,
    pub busy: u32,
    pub clock: fn() -> u64,
    pub receive_enable: (usize, u32),
    pub transmit_enable: (usize, u32),
}

/// How long a write waits for the bus: FreeBSD's 2000 polls of 50 µs.
const INTERLOCK_NS: u64 = 100_000_000;

impl Interlock {
    /// Waits for the bus, then writes.
    pub fn write(&self, regs: &Mmio, at: usize, value: u32) {
        let until = (self.clock)().saturating_add(INTERLOCK_NS);
        while regs.read32(self.busy_at) & self.busy != 0 && (self.clock)() < until {
            core::hint::spin_loop();
        }
        regs.write32(at, value);
    }

    /// Writes a tail and reads it back: whether it took. One that did not
    /// turns its unit off, as the card may have taken a wrong one.
    fn write_tail(&self, regs: &Mmio, at: usize, value: u32, enable: (usize, u32)) -> bool {
        self.write(regs, at, value);
        if regs.read32(at) == value {
            return true;
        }
        let (control, bit) = enable;
        let on = regs.read32(control);
        self.write(regs, control, on & !bit);
        false
    }
}

/// Writes a register, through `interlock` if there is one.
fn write(regs: &Mmio, interlock: Option<&Interlock>, at: usize, value: u32) {
    match interlock {
        Some(interlock) => interlock.write(regs, at, value),
        None => regs.write32(at, value),
    }
}

/// The rings of a card with one queue each way, at `queues`, of so many
/// descriptors: see [`Receiver::new`] and [`Transmitter::new`].
pub fn pair(
    regs: &Mmio,
    queues: Queues,
    format: Format,
    (receive, transmit): (usize, usize),
    interlock: Option<Interlock>,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
) -> Result<(Receiver, Transmitter), Error> {
    let receiver = Receiver::new(regs, queues.receive, format, receive, interlock, alloc)?;
    let transmitter = Transmitter::new(regs, queues.transmit, format, transmit, interlock, alloc)?;
    Ok((receiver, transmitter))
}

/// A receive queue's ring, as the card and the driver share it.
pub struct Receiver {
    regs: Mmio,
    /// Where its tail register is.
    tail_at: usize,
    format: Format,
    ring: Ring,
    /// The next descriptor the card fills.
    next: usize,
    /// The tail as the card has it, and as it should be.
    tail: (usize, usize),
    /// The longest frame to take.
    longest: usize,
    dropped: u64,
    interlock: Option<Interlock>,
    /// Whether a tail did not take, and the card's receiver stopped.
    broken: bool,
}

/// A frame the card wrote: in how many descriptors, how long it is, and what
/// its last one says. No frame is as long as one whose end the card never
/// said.
struct Whole {
    descriptors: usize,
    len: usize,
    last: Received,
}

impl Receiver {
    /// Allocates a ring of `count` descriptors of `format`, a multiple of 8
    /// (a ring is a multiple of 128 bytes), and tells the card where it is,
    /// by the registers that start at `queue`, each written through
    /// `interlock`, if there is one. It is empty: once the queue is on,
    /// [`Receiver::flush`] hands the card every descriptor but one. The
    /// queue must be off.
    pub fn new(
        regs: &Mmio,
        queue: usize,
        format: Format,
        count: usize,
        interlock: Option<Interlock>,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Receiver, Error> {
        let mut receiver = Receiver::with_tail(regs, queue + queue::TAIL, format, count, alloc)?;
        receiver.interlock = interlock;
        receiver.ring.tell(queue, |at, value| write(regs, interlock.as_ref(), at, value));
        Ok(receiver)
    }

    /// As [`Receiver::new`], for a card that is told where the ring is in
    /// another way ([`Receiver::address`]), and has a register for its tail,
    /// at `tail_at`, alone.
    // Out of line, so that its caller's stack has one copy of it.
    #[inline(never)]
    pub fn with_tail(
        regs: &Mmio,
        tail_at: usize,
        format: Format,
        count: usize,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Receiver, Error> {
        debug_assert!(count.is_multiple_of(8) && count >= 8);
        let ring = Ring::new(count, alloc)?;
        for index in 0..count {
            ring.descriptors.write64(Ring::at(index), ring.slots.phys(index));
        }
        Ok(Receiver {
            regs: regs.clone(),
            tail_at,
            format,
            ring,
            next: 0,
            tail: (0, count - 1),
            longest: format.longest(),
            dropped: 0,
            interlock: None,
            broken: false,
        })
    }

    /// How many descriptors it has.
    pub fn count(&self) -> usize {
        self.ring.count
    }

    /// Where its descriptors are, for the card.
    pub fn address(&self) -> u64 {
        self.ring.descriptors.phys()
    }

    /// Whether a tail write was lost, so that the card stopped.
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// How many received frames were dropped.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Whether a received frame waits.
    pub fn is_waiting(&self) -> bool {
        self.whole().is_some()
    }

    /// What descriptor `index` says, if the card is done with it.
    fn received(&self, index: usize) -> Option<Received> {
        self.format.received(self.ring.word(index))?;
        device_barrier();
        // Read again after the barrier: the rest of it may have been written
        // after what says that it is done was seen.
        self.format.received(self.ring.word(index))
    }

    /// The next frame, if the card has written the whole of it. One whose
    /// pieces are not as the card lays them out, each but the last as long
    /// as its slot and none longer, is damaged: what the card did not write
    /// of it would be read as what was there before.
    fn whole(&self) -> Option<Whole> {
        let (mut index, mut len, mut fits) = (self.next, 0, true);
        // The card never has the descriptor its tail is at.
        let most = self.ring.count - 1;
        for descriptors in 1..=most {
            let mut last = self.received(index)?;
            len += last.len;
            if last.ends {
                last.damaged |= !fits || last.len > SLOT;
                return Some(Whole { descriptors, len, last });
            }
            fits &= last.len == SLOT;
            index = next(index, self.ring.count);
        }
        Some(Whole { descriptors: most, len: usize::MAX, last: Received::default() })
    }

    /// Copies the next received frame into `frame`, as
    /// [`radix_nic::Nic::take`] says, giving its descriptors back.
    pub fn take(&mut self, frame: &mut [u8]) -> Option<Taken> {
        // No more than the ring holds, so that a card that fills one bad
        // frame after another does not keep its caller here.
        for _ in 0..self.ring.count {
            let Whole { descriptors, len, last } = self.whole()?;
            let good = !last.damaged && (MIN_FRAME..=self.longest).contains(&len);
            let len = len.min(frame.len());
            for descriptor in 0..descriptors {
                let (index, at) = (self.next, Ring::at(self.next));
                if good {
                    // Every slot of a frame but its last is full.
                    let end = len.min((descriptor + 1) * SLOT);
                    let start = end.min(descriptor * SLOT);
                    self.ring.slots.read(index, &mut frame[start..end]);
                }
                // Handed back: its address again, its status cleared (in
                // the advanced format, the header buffer's address, none).
                self.ring.descriptors.write64(at, self.ring.slots.phys(index));
                self.ring.descriptors.write64(at + 8, 0);
                self.tail.1 = index;
                self.next = next(index, self.ring.count);
            }
            if good {
                let note = Note { checked: last.checked, work: None };
                return Some(Taken { len, note });
            }
            self.dropped += 1;
        }
        None
    }

    /// Gives the card the descriptors handed back since the last time.
    pub fn flush(&mut self) {
        let (told, tail) = self.tail;
        if told == tail {
            return;
        }
        device_barrier();
        let at = self.tail_at;
        match &self.interlock {
            None => self.regs.write32(at, tail as u32),
            Some(interlock) => {
                let enable = interlock.receive_enable;
                self.broken |= !interlock.write_tail(&self.regs, at, tail as u32, enable);
            }
        }
        self.tail.0 = tail;
    }
}

/// A transmit queue's ring, as the card and the driver share it.
pub struct Transmitter {
    regs: Mmio,
    /// Where its tail register is.
    tail_at: usize,
    format: Format,
    ring: Ring,
    /// The next descriptor to fill.
    next: usize,
    /// The tail as the card has it.
    told: usize,
    /// The oldest descriptor the card may still be sending.
    unsent: usize,
    /// The context the card has, from the last packet that needed one, if
    /// it keeps it.
    context: Option<Context>,
    /// The longest frame to send.
    longest: usize,
    interlock: Option<Interlock>,
    /// Whether a tail did not take, and the card's transmitter stopped.
    broken: bool,
}

impl Transmitter {
    /// As [`Receiver::new`], for a transmit queue: nothing is handed over
    /// until there is a frame to send.
    pub fn new(
        regs: &Mmio,
        queue: usize,
        format: Format,
        count: usize,
        interlock: Option<Interlock>,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Transmitter, Error> {
        let mut transmitter =
            Transmitter::with_tail(regs, queue + queue::TAIL, format, count, alloc)?;
        transmitter.interlock = interlock;
        transmitter.ring.tell(queue, |at, value| write(regs, interlock.as_ref(), at, value));
        Ok(transmitter)
    }

    /// As [`Transmitter::new`], for a card that is told where the ring is in
    /// another way, as [`Receiver::with_tail`] says.
    // Out of line, so that its caller's stack has one copy of it.
    #[inline(never)]
    pub fn with_tail(
        regs: &Mmio,
        tail_at: usize,
        format: Format,
        count: usize,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Transmitter, Error> {
        debug_assert!(count.is_multiple_of(8) && count >= 8);
        let ring = Ring::new(count, alloc)?;
        Ok(Transmitter {
            regs: regs.clone(),
            tail_at,
            format,
            ring,
            next: 0,
            told: 0,
            unsent: 0,
            context: None,
            longest: MAX_FRAME,
            interlock: None,
            broken: false,
        })
    }

    /// How many descriptors it has.
    pub fn count(&self) -> usize {
        self.ring.count
    }

    /// Where its descriptors are, for the card.
    pub fn address(&self) -> u64 {
        self.ring.descriptors.phys()
    }

    /// Whether a tail write was lost, so that the card stopped.
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// What the card does to a packet it sends.
    pub fn offloads(&self) -> Offloads {
        self.format.offloads()
    }

    /// The longest frame the card can be told to send.
    pub fn longest(&self) -> usize {
        self.format.longest()
    }

    /// Sends frames of up to `bytes` from now on, at most
    /// [`Transmitter::longest`].
    pub fn set_longest(&mut self, bytes: usize) {
        self.longest = bytes.min(self.longest());
    }

    /// Takes back the descriptors of packets the card has sent. It reports
    /// the last of each packet only, after which it needs none before it.
    fn reclaim(&mut self) {
        let mut index = self.unsent;
        while index != self.next {
            let word = self.ring.word(index);
            index = next(index, self.ring.count);
            if self.format.is_sent(word) {
                self.unsent = index;
            } else if self.format.reports(word) {
                break;
            }
        }
    }

    /// How many descriptors are free, but the one that tells a full ring
    /// from an empty one.
    fn free(&self) -> usize {
        let count = self.ring.count;
        (self.unsent + count - self.next - 1) % count
    }

    /// Whether a frame can be sent now, or a packet as long as any the card
    /// cuts.
    pub fn can_send(&mut self) -> bool {
        self.reclaim();
        let needed = if self.offloads().cut > 0 { DESCRIPTORS_MOST } else { 1 };
        self.free() >= needed
    }

    /// Copies `packet` into slots and fills in their descriptors, as
    /// [`radix_nic::Nic::send`] says, for the card to do `work` to it if
    /// there is some.
    pub fn send(&mut self, packet: &[u8], work: Option<Work>) -> bool {
        let len = packet.len();
        // The payload of a packet that is more than one frame.
        let payload = work.and_then(|work| {
            let payload = len.checked_sub(usize::from(work.headers.payload))?;
            (work.cut > 0 && payload > usize::from(work.cut)).then_some(payload)
        });
        let work = work.map(|work| if payload.is_some() { work } else { Work { cut: 0, ..work } });
        let can = self.offloads();
        let most = if payload.is_some() { can.cut } else { self.longest };
        if work.is_some() && !can.checksums || !(MIN_FRAME..=most).contains(&len) {
            return false;
        }
        let context = work
            .as_ref()
            .and_then(|work| self.format.context(work, payload.unwrap_or(0)))
            .filter(|new| !self.format.keeps_context() || self.context.as_ref() != Some(new));
        self.reclaim();
        if self.free() < len.div_ceil(SLOT) + usize::from(context.is_some()) {
            return false;
        }
        if let Some([low, high]) = context {
            let at = Ring::at(self.next);
            self.ring.descriptors.write64(at, low);
            self.ring.descriptors.write64(at + 8, high);
            self.next = next(self.next, self.ring.count);
            self.context = context;
        }
        let first = self.next;
        // One too short for the card, which has a single slot, is longer by
        // these zeros.
        let more = self.format.shortest().saturating_sub(len);
        let told = payload.unwrap_or(len + more);
        let last = len.div_ceil(SLOT) - 1;
        for (number, piece) in packet.chunks(SLOT).enumerate() {
            let (index, at) = (self.next, Ring::at(self.next));
            self.ring.slots.write(index, piece);
            let bytes = piece.len() + more;
            let word = self.format.transmit_word(bytes, told, number == last, work.as_ref());
            self.ring.descriptors.write64(at, self.ring.slots.phys(index));
            self.ring.descriptors.write64(at + 8, word);
            self.next = next(index, self.ring.count);
        }
        if more > 0 {
            self.ring.slots.write_at(first, len, &[0; MIN_FRAME][..more]);
        }
        if let Some(work) = &work {
            self.prepare(first, packet, work);
        }
        true
    }

    /// Makes the headers of `packet`, in slot `first`, as the card wants to
    /// find them: the pseudo-header's sum in the checksum's place, and, in a
    /// packet to cut, no length and no IPv4 checksum, which it fills in.
    fn prepare(&self, first: usize, packet: &[u8], work: &Work) {
        let headers = &work.headers;
        let (ip, transport) = (usize::from(headers.ip), usize::from(headers.transport));
        let covered = if work.cut > 0 { 0 } else { packet.len() - transport };
        let sum = headers.pseudo(packet, covered);
        let slots = &self.ring.slots;
        slots.write_at(first, headers.sum_at(), &sum.to_be_bytes());
        match (work.cut, headers.v6) {
            (0, _) => {}
            (_, true) => slots.write_at(first, ip + 4, &[0; 2]),
            (_, false) => {
                slots.write_at(first, ip + 2, &[0; 2]);
                slots.write_at(first, ip + 10, &[0; 2]);
            }
        }
    }

    /// Tells the card of the packets handed to it since the last time.
    pub fn flush(&mut self) {
        if self.told == self.next {
            return;
        }
        device_barrier();
        let (at, tail) = (self.tail_at, self.next as u32);
        match &self.interlock {
            None => self.regs.write32(at, tail),
            Some(interlock) => {
                let enable = interlock.transmit_enable;
                self.broken |= !interlock.write_tail(&self.regs, at, tail, enable);
            }
        }
        self.told = self.next;
    }
}
