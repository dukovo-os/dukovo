// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The X710's queues: their contexts, on and off, and the vectors they
//! raise. The function sends with its first queue, and receives with as many
//! as it has lanes, or with the first.
//!
//! Vector 0 is raised for room to send, when the driver asks for that, and
//! without lanes for frames too; vector *n* + 1 for lane *n*. Each masks
//! itself as the card raises it, and is unmasked with one register, whose
//! write has the card raise it at once if something came in between. The card
//! writes a vector's descriptors back before it raises it, and until then
//! only four at a time.

use radix_hw::{Dma, Mmio};
use radix_nic::{Delay, Error, Interrupt, Lane as _, SLOT, Spread, wait_for};

use super::firmware::LONGEST;
use super::memory::{Context, Memory};
use super::reg;
use crate::Lane;
use crate::lanes::OFF_READS;
use crate::rings::{Format, Receiver, Transmitter};

/// The descriptors in each ring: at 10 Gb/s, as much as comes in and goes
/// out in half a millisecond.
pub const RECEIVE: usize = 512;
const TRANSMIT: usize = 512;

/// How long a queue has to go on, and how often it is looked at; and how
/// long before the card knows that a transmit queue is to go on, or off.
const QUEUE_US: u32 = 10_000;
const STEP_US: u32 = 10;
const TOLD_US: u32 = 10;
const KNOWN_READS: usize = 500;

/// The units of the address of a ring, and of the size of a buffer, in a
/// context.
const RING_UNIT: u64 = 128;
const BUFFER_UNIT: usize = 128;

/// At most about 40,000 interrupts a second for each vector: 24 us between
/// two, in units of 2 us.
const INTERVAL: u32 = 12;

/// The entries of the table that a hash picks a queue from.
pub const TABLE: usize = 512;
/// The kinds of packet whose addresses and ports are hashed, a bit for each:
/// UDP, TCP, SCTP, others and fragments, over IPv4 and over IPv6.
const HASHED: u64 = (1 << 31)
    | (1 << 33)
    | (1 << 34)
    | (1 << 35)
    | (1 << 36)
    | (1 << 41)
    | (1 << 43)
    | (1 << 44)
    | (1 << 45)
    | (1 << 46);
/// Those that the X722 tells from them: UDP to one and to many, and TCP's
/// first packet.
const HASHED_X722: u64 = (1 << 29) | (1 << 30) | (1 << 32) | (1 << 39) | (1 << 40) | (1 << 42);

/// The ring of the receive queue numbered `queue`, which is off, with its
/// context.
pub fn receiver(
    regs: &Mmio,
    memory: &Memory,
    queue: usize,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
) -> Result<Receiver, Error> {
    let tail = reg::QRX_TAIL + 4 * queue;
    let receiver = Receiver::with_tail(regs, tail, Format::I40e, RECEIVE, alloc)?;
    let context = Context::new(&[
        // The ring's address and length; and the size of a slot.
        (32, 57, receiver.address() / RING_UNIT),
        (89, 13, RECEIVE as u64),
        (102, 7, (SLOT / BUFFER_UNIT) as u64),
        // The check sequence is stripped. (Descriptors are of 16 bytes, and
        // tags stay in the frames, with 0s.)
        (117, 1, 1),
        // The longest frame, over several slots.
        (174, 14, u64::from(LONGEST)),
        // Descriptors are fetched and written back with hints for the
        // processor's cache, told of as running out below 64, and fetched
        // before they are needed.
        (193, 1, 1),
        (194, 1, 1),
        (198, 3, 1),
        (201, 1, 1),
    ]);
    memory.set_receive(queue, context);
    regs.write32(tail, 0);
    Ok(receiver)
}

/// The ring of the function's first transmit queue, which is off, with its
/// context: the function's numbered `function`, for its VSI's `queue_set`.
pub fn transmitter(
    regs: &Mmio,
    memory: &Memory,
    function: usize,
    queue_set: u16,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
) -> Result<Transmitter, Error> {
    let transmitter = Transmitter::with_tail(regs, reg::QTX_TAIL, Format::I40e, TRANSMIT, alloc)?;
    let context = Context::new(&[
        // That it is new; the ring's address and length; and its queue set.
        (30, 1, 1),
        (32, 57, transmitter.address() / RING_UNIT),
        (128 + 33, 13, TRANSMIT as u64),
        (7 * 128 + 84, 10, queue_set.into()),
    ]);
    memory.set_transmit(0, context);
    regs.write32(reg::QTX_CTL, reg::QUEUE_OF_FUNCTION | ((function as u32) << 2));
    regs.write32(reg::QTX_TAIL, 0);
    Ok(transmitter)
}

/// Turns the receive queue `queue` on, whose ring is to be told of slots
/// after that.
pub fn receive(regs: &Mmio, queue: usize, delay: &mut Delay<'_>) -> Result<(), Error> {
    turn_on(regs, reg::QRX_ENA + 4 * queue, delay)
        .then_some(())
        .ok_or(Error::Timeout("turning a receive queue on"))
}

/// Turns the function's first transmit queue on, `first` among the card's.
pub fn transmit(regs: &Mmio, first: usize, delay: &mut Delay<'_>) -> Result<(), Error> {
    announce(regs, first, reg::GOES_ON);
    delay(TOLD_US);
    turn_on(regs, reg::QTX_ENA, delay)
        .then_some(())
        .ok_or(Error::Timeout("turning the transmit queue on"))
}

fn turn_on(regs: &Mmio, control: usize, delay: &mut Delay<'_>) -> bool {
    regs.write32(control, reg::QUEUE_REQUEST);
    wait_for(delay, QUEUE_US, STEP_US, || regs.read32(control) & reg::QUEUE_ON != 0)
}

/// Tells the card that the transmit queue numbered `queue` among all of its
/// is to go off or on, as `how` says.
pub fn announce(regs: &Mmio, queue: usize, how: u32) {
    // The register for each 128 queues.
    let at = reg::GLLAN_TXPRE_QDIS + 4 * (queue / 128);
    regs.write32(at, (queue % 128) as u32 | how);
}

/// Sets up a lane for each queue that `spread` asks for, and gives it to
/// `give`, which says whether it had room for it.
pub fn open_lanes(
    regs: &Mmio,
    memory: &Memory,
    spread: Spread,
    give: &mut dyn FnMut(Lane) -> bool,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut Delay<'_>,
) -> Result<(), Error> {
    for queue in 0..spread.lanes() {
        let control = (reg::QRX_ENA + 4 * queue, reg::QUEUE_ON);
        let unmask = (reg::PFINT_DYN_CTLN + 4 * queue, reg::UNMASK);
        let receiver = receiver(regs, memory, queue, alloc)?;
        // It turns the queue off again if that fails.
        let mut lane = Lane::new(regs, receiver, control, unmask);
        receive(regs, queue, delay)?;
        lane.flush();
        if !give(lane) {
            return Err(Error::NoMemory);
        }
    }
    Ok(())
}

/// Turns off the vectors and the queues of a function that has `receives`
/// receive queues, and whose first transmit queue is `first` among the
/// card's, without sleeping.
pub fn halt(regs: &Mmio, first: usize, receives: usize) {
    regs.write32(reg::PFINT_ICR0_ENA, 0);
    regs.write32(reg::PFINT_DYN_CTL0, reg::NO_INTERVAL);
    for queue in 0..receives {
        regs.write32(reg::PFINT_DYN_CTLN + 4 * queue, reg::NO_INTERVAL);
        regs.write32(reg::QRX_ENA + 4 * queue, 0);
    }
    announce(regs, first, reg::GOES_OFF);
    // It is to know that for a while: a read takes about a microsecond.
    for _ in 0..KNOWN_READS {
        let _ = regs.read32(reg::QTX_ENA);
    }
    regs.write32(reg::QTX_ENA, 0);
    let receives = (0..receives).map(|queue| reg::QRX_ENA + 4 * queue);
    for control in receives.chain([reg::QTX_ENA]) {
        let _ = (0..OFF_READS).any(|_| regs.read32(control) & reg::QUEUE_ON == 0);
    }
}

/// Fills in the registers that spread frames by their hash, on an X710.
pub fn spread(regs: &Mmio, spread: Spread) {
    for (number, word) in spread.key().enumerate() {
        regs.write32(reg::PFQF_HKEY + reg::APART * number, word);
    }
    for (number, word) in spread.table(TABLE).enumerate() {
        regs.write32(reg::PFQF_HLUT + reg::APART * number, word);
    }
}

/// The kinds of packet to be hashed, in the halves of their two registers.
pub fn hashed(is_x722: bool) -> [u32; 2] {
    let kinds = HASHED | if is_x722 { HASHED_X722 } else { 0 };
    [kinds as u32, (kinds >> 32) as u32]
}

/// Has each queue raise its vector, all of which stay masked.
pub fn set_vectors(regs: &Mmio, interrupt: Interrupt) {
    let last = reg::NO_QUEUE << reg::NEXT_SHIFT;
    regs.write32(reg::PFINT_ICR0_ENA, 0);
    regs.write32(reg::PFINT_ITR0, INTERVAL);
    match interrupt {
        Interrupt::Polled | Interrupt::Msi => {
            // Queue 0's frames, and then its room to send.
            regs.write32(reg::PFINT_LNKLST0, 0);
            regs.write32(reg::QINT_RQCTL, reg::RAISES | reg::NEXT_TRANSMITS);
        }
        Interrupt::Lanes(spread) => {
            regs.write32(reg::PFINT_LNKLST0, reg::TRANSMITS);
            for lane in 0..spread.lanes() {
                let (at, vector) = (4 * lane, lane as u32 + 1);
                regs.write32(reg::PFINT_ITRN + at, INTERVAL);
                regs.write32(reg::PFINT_LNKLSTN + at, lane as u32);
                regs.write32(reg::QINT_RQCTL + at, reg::RAISES | last | vector);
            }
        }
    }
    regs.write32(reg::QINT_TQCTL, reg::RAISES | last);
}

/// Has the card raise the vectors that `interrupt` has for frames from now
/// on. The one for room to send waits until there is none.
pub fn unmask(regs: &Mmio, interrupt: Interrupt) {
    match interrupt {
        // It stays masked, but descriptors are written back by it.
        Interrupt::Polled => regs.write32(reg::PFINT_DYN_CTL0, reg::WRITES_BACK | reg::NO_INTERVAL),
        Interrupt::Msi => regs.write32(reg::PFINT_DYN_CTL0, reg::UNMASK),
        Interrupt::Lanes(spread) => {
            for lane in 0..spread.lanes() {
                regs.write32(reg::PFINT_DYN_CTLN + 4 * lane, reg::UNMASK);
            }
        }
    }
}
