// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Receive and transmit rings of 16-byte descriptors ([`Receiver`] and
//! [`Transmitter`]), each with a [`Slots`] buffer for every descriptor: the
//! legacy descriptors every e1000 and e1000e controller has (8254x Software
//! Developer's Manual, sections 3.2.3 and 3.3.3), or the advanced ones of
//! igb's (82576 datasheet, sections 7.1.5 and 7.2.2), whose fields sit
//! elsewhere.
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
//! With advanced descriptors the card makes the checksums of TCP and UDP,
//! and cuts a long TCP packet into frames (ADR 0674): a descriptor of its
//! own, the context, says before the packet where its headers are and how
//! long the frames may be, and stands until the next one. The card is given
//! the sum of the pseudo-header in the checksum's field, without the length
//! for a packet it cuts, whose frames each have their own.

use radix_hw::{Dma, Mmio, device_barrier};
use radix_nic::{
    BESIDES, Error, LARGE, MAX_FRAME, MIN_FRAME, Note, Offloads, PAGE, SLOT, Slots, Taken,
    Transport, Work, next,
};

/// The bytes of a descriptor.
pub const DESCRIPTOR: usize = 16;

/// A receive descriptor's status: the card is done with it.
const RX_DD: u32 = 0x01;
/// A receive descriptor's status: its buffer ends the frame.
const RX_EOP: u32 = 0x02;
/// A legacy receive descriptor's errors, in the byte after its status,
/// that make its frame worth nothing: a CRC or alignment error, a symbol
/// error, a sequence error, a carrier extension error and an RX data
/// error. The checksum errors are about offloads, which are off.
const LEGACY_RX_ERRORS: u32 = (0x01 | 0x02 | 0x04 | 0x10 | 0x80) << 8;
/// The same errors of an advanced receive descriptor, in the top bits of
/// its status word (`E1000_RXDEXT_ERR_FRAME_ERR_MASK`).
const ADVANCED_RX_ERRORS: u32 = 0x0100_0000 | 0x0200_0000 | 0x0400_0000 | 0x1000_0000 | 0x8000_0000;
/// ixgbe's, in other bits of the same word: a CRC, length, packet,
/// oversize or undersize error, the last the 82599's any MAC error
/// (`IXGBE_RXDADV_ERR_FRAME_ERR_MASK`).
const IXGBE_RX_ERRORS: u32 = 0x0100_0000 | 0x0200_0000 | 0x0800_0000 | 0x1000_0000 | 0x2000_0000;
/// An advanced receive descriptor's status: the card did not look at the
/// checksums (igb's), and it looked at UDP's (igb's), or at TCP's (igb's)
/// or either (ixgbe's).
const RX_IXSM: u32 = 0x04;
const RX_UDPCS: u32 = 0x10;
const RX_TCPCS: u32 = 0x20;
/// The errors it may find there, in TCP's or UDP's and in IPv4's: igb's
/// bits, and ixgbe's.
const ADVANCED_RX_SUMS: u32 = 0x2000_0000 | 0x4000_0000;
const IXGBE_RX_SUMS: u32 = 0x4000_0000 | 0x8000_0000;

/// A transmit descriptor's command: end of packet.
const TX_EOP: u64 = 0x01;
/// A transmit descriptor's command: insert the frame check sequence.
const TX_IFCS: u64 = 0x02;
/// A transmit descriptor's command: report its status.
const TX_RS: u64 = 0x08;
/// An advanced transmit descriptor's command: it is an advanced one.
const TX_DEXT: u64 = 0x20;
/// An advanced transmit descriptor's type: data.
const TX_DTYP_DATA: u64 = 0x3 << 20;
/// Where an advanced transmit descriptor holds the frame's length again,
/// as its payload's.
const TX_PAYLEN_SHIFT: u32 = 46;
/// An advanced transmit descriptor's command: cut the packet as its context
/// says.
const TX_TSE: u64 = 0x80;
/// What an advanced transmit descriptor's second half says is to be done:
/// the IPv4 header's checksum, TCP's or UDP's, and, on ixgbe, that there is
/// a context to look at.
const TX_IXSM: u64 = 1 << 40;
const TX_TXSM: u64 = 1 << 41;
const TX_CC: u64 = 1 << 39;
/// A context descriptor's third dword: that it is one, and an advanced one;
/// that the packet is IPv4; and that it is TCP, not UDP.
const CONTEXT: u32 = (0x2 << 20) | (1 << 29);
const CONTEXT_IPV4: u32 = 1 << 10;
const CONTEXT_TCP: u32 = 1 << 11;
/// A transmit descriptor's status: the card is done with it.
const TX_DD: u8 = 0x01;
/// The most descriptors a packet takes: one for each slot of its bytes, and
/// its context.
const DESCRIPTORS_MOST: usize = LARGE.div_ceil(SLOT) + 1;

/// Which descriptors a card's rings hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The e1000's and e1000e's: a receive descriptor's length at byte
    /// 8, its status at 12 and its errors at 13.
    Legacy,
    /// igb's advanced descriptors, one buffer each: a receive
    /// descriptor's status and errors in the word at byte 8, its length
    /// at 12; a transmit descriptor of type data with its length twice.
    Advanced,
    /// ixgbe's, igb's but for the bits of a receive descriptor's errors.
    Ixgbe,
}

impl Format {
    /// Where a receive descriptor's status word is, and where its length.
    fn receive_fields(self) -> (usize, usize, u32) {
        match self {
            Format::Legacy => (12, 8, LEGACY_RX_ERRORS),
            Format::Advanced => (8, 12, ADVANCED_RX_ERRORS),
            Format::Ixgbe => (8, 12, IXGBE_RX_ERRORS),
        }
    }

    /// Whether the card says in `status` that a frame's TCP or UDP
    /// checksum is right. One it says is wrong is looked at again by the
    /// stack, which counts it: the 82599 also says so of a UDP datagram
    /// sent without one.
    fn checked(self, status: u32) -> bool {
        match self {
            Format::Legacy => false,
            Format::Advanced => {
                status & RX_IXSM == 0
                    && status & (RX_TCPCS | RX_UDPCS) != 0
                    && status & ADVANCED_RX_SUMS == 0
            }
            Format::Ixgbe => status & RX_TCPCS != 0 && status & IXGBE_RX_SUMS == 0,
        }
    }

    /// The second half of a transmit descriptor with `piece` bytes of a
    /// packet, the last ones or not, whose length is to be told as `len`.
    fn transmit_word(self, piece: usize, len: usize, last: bool) -> u64 {
        let ends = if last { TX_EOP | TX_RS } else { 0 };
        match self {
            Format::Legacy => piece as u64 | ((TX_IFCS | ends) << 24),
            Format::Advanced | Format::Ixgbe => {
                piece as u64
                    | TX_DTYP_DATA
                    | ((TX_IFCS | TX_DEXT | ends) << 24)
                    | ((len as u64) << TX_PAYLEN_SHIFT)
            }
        }
    }

    /// What the second half of each of a packet's descriptors says besides
    /// for the card to do `work` to it.
    fn work_word(self, work: &Work) -> u64 {
        let context = if self == Format::Ixgbe { TX_CC } else { 0 };
        let cut = match (work.cut, work.headers.v6) {
            (0, _) => 0,
            (_, true) => TX_TSE << 24,
            (_, false) => (TX_TSE << 24) | TX_IXSM,
        };
        TX_TXSM | context | cut
    }

    /// What a card with these descriptors does to a packet it sends.
    pub fn offloads(self) -> Offloads {
        match self {
            Format::Legacy => Offloads::default(),
            Format::Advanced | Format::Ixgbe => Offloads { checksums: true, cut: LARGE },
        }
    }

    /// The longest frame a card with these descriptors sends and takes,
    /// without its check sequence: igb's datasheets allow 9.5 KiB, of which
    /// every system uses an MTU of 9,216; ixgbe's 15.5 KiB, of which 9,710,
    /// the most that all its members take.
    pub fn longest(self) -> usize {
        match self {
            Format::Legacy => MAX_FRAME,
            Format::Advanced => 9_216 + BESIDES,
            Format::Ixgbe => 9_710 + BESIDES,
        }
    }
}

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
    /// Where its registers start.
    queue: usize,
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

/// A frame the card wrote: in how many descriptors, how long it is, and the
/// status in its last one. No frame is as long as one whose end the card
/// never said.
struct Whole {
    descriptors: usize,
    len: usize,
    status: u32,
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
        debug_assert!(count.is_multiple_of(8) && count >= 8);
        let ring = Ring::new(count, alloc)?;
        for index in 0..count {
            ring.descriptors.write64(Ring::at(index), ring.slots.phys(index));
        }
        ring.tell(queue, |at, value| write(regs, interlock.as_ref(), at, value));
        Ok(Receiver {
            regs: regs.clone(),
            queue,
            format,
            ring,
            next: 0,
            tail: (0, count - 1),
            longest: format.longest(),
            dropped: 0,
            interlock,
            broken: false,
        })
    }

    /// How many descriptors it has.
    pub fn count(&self) -> usize {
        self.ring.count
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

    /// The status of descriptor `index`, if the card is done with it.
    fn status(&self, index: usize) -> Option<u32> {
        let (status_at, ..) = self.format.receive_fields();
        let at = Ring::at(index) + status_at;
        if self.ring.descriptors.read32(at) & RX_DD == 0 {
            return None;
        }
        device_barrier();
        // Read again after the barrier: the rest of the word may have been
        // written after DD was seen.
        Some(self.ring.descriptors.read32(at))
    }

    /// The next frame, if the card has written the whole of it.
    fn whole(&self) -> Option<Whole> {
        let (_, len_at, _) = self.format.receive_fields();
        let (mut index, mut len, mut status) = (self.next, 0, 0);
        // The card never has the descriptor its tail is at.
        for descriptors in 1..self.ring.count {
            status = self.status(index)?;
            len += usize::from(self.ring.descriptors.read16(Ring::at(index) + len_at));
            if status & RX_EOP != 0 {
                return Some(Whole { descriptors, len, status });
            }
            index = next(index, self.ring.count);
        }
        Some(Whole { descriptors: self.ring.count - 1, len: usize::MAX, status })
    }

    /// Copies the next received frame into `frame`, as
    /// [`radix_nic::Nic::take`] says, giving its descriptors back.
    pub fn take(&mut self, frame: &mut [u8]) -> Option<Taken> {
        let (_, _, errors) = self.format.receive_fields();
        // No more than the ring holds, so that a card that fills one bad
        // frame after another does not keep its caller here.
        for _ in 0..self.ring.count {
            let Whole { descriptors, len, status } = self.whole()?;
            let good = status & errors == 0 && (MIN_FRAME..=self.longest).contains(&len);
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
                let note = Note { checked: self.format.checked(status), work: None };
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
        let at = self.queue + queue::TAIL;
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

/// What a context descriptor says of a packet: how long its headers are,
/// what they are, and how it is to be cut.
type Context = [u32; 3];

/// The context of a packet for `work` to be done to.
fn context(work: &Work) -> Context {
    let headers = &work.headers;
    let (ip, transport) = (u32::from(headers.ip), u32::from(headers.transport));
    let version = if headers.v6 { 0 } else { CONTEXT_IPV4 };
    let protocol = if headers.protocol == Transport::Tcp { CONTEXT_TCP } else { 0 };
    let cut = match work.cut {
        0 => 0,
        cut => (u32::from(cut) << 16) | ((u32::from(headers.payload) - transport) << 8),
    };
    [(ip << 9) | (transport - ip), CONTEXT | version | protocol, cut]
}

/// A transmit queue's ring, as the card and the driver share it.
pub struct Transmitter {
    regs: Mmio,
    /// Where its registers start.
    queue: usize,
    format: Format,
    ring: Ring,
    /// The next descriptor to fill.
    next: usize,
    /// The tail as the card has it.
    told: usize,
    /// The oldest descriptor the card may still be sending.
    unsent: usize,
    /// The context the card has, from the last packet that needed one.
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
        debug_assert!(count.is_multiple_of(8) && count >= 8);
        let ring = Ring::new(count, alloc)?;
        ring.tell(queue, |at, value| write(regs, interlock.as_ref(), at, value));
        Ok(Transmitter {
            regs: regs.clone(),
            queue,
            format,
            ring,
            next: 0,
            told: 0,
            unsent: 0,
            context: None,
            longest: MAX_FRAME,
            interlock,
            broken: false,
        })
    }

    /// How many descriptors it has.
    pub fn count(&self) -> usize {
        self.ring.count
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
            let at = Ring::at(index);
            index = next(index, self.ring.count);
            if self.ring.descriptors.read8(at + 12) & TX_DD != 0 {
                self.unsent = index;
            } else if self.ring.descriptors.read64(at + 8) & (TX_RS << 24) != 0 {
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
        let context = work.as_ref().map(context).filter(|new| self.context.as_ref() != Some(new));
        self.reclaim();
        if self.free() < len.div_ceil(SLOT) + usize::from(context.is_some()) {
            return false;
        }
        if let Some([lengths, kind, cut]) = context {
            let at = Ring::at(self.next);
            self.ring.descriptors.write64(at, u64::from(lengths));
            self.ring.descriptors.write64(at + 8, u64::from(kind) | (u64::from(cut) << 32));
            self.next = next(self.next, self.ring.count);
            self.context = context;
        }
        let first = self.next;
        let told = payload.unwrap_or(len);
        let besides = work.as_ref().map_or(0, |work| self.format.work_word(work));
        let last = len.div_ceil(SLOT) - 1;
        for (number, piece) in packet.chunks(SLOT).enumerate() {
            let (index, at) = (self.next, Ring::at(self.next));
            self.ring.slots.write(index, piece);
            let word = self.format.transmit_word(piece.len(), told, number == last);
            self.ring.descriptors.write64(at, self.ring.slots.phys(index));
            self.ring.descriptors.write64(at + 8, word | besides);
            self.next = next(index, self.ring.count);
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
        let (at, tail) = (self.queue + queue::TAIL, self.next as u32);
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
