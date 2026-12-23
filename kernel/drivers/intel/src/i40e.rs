// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The i40e family: Intel's X710, XL710 and XXV710, cards of up to four
//! ports of 10, 25 or 40 gigabits, and the X722 in the chipset of Xeon
//! processors (ADR 0680).
//!
//! Most of such a card is its firmware's. A driver has registers for its
//! queues and its interrupts, and asks for the rest with commands
//! ([`firmware`]) on a queue of their own ([`admin`]): the link, which frames
//! the function takes, what the port's module is. The firmware takes its time
//! to answer, so the driver comes in two parts: the [`Card`], which sends and
//! receives by registers and memory alone and never waits, and the [`Jack`],
//! which has the admin queue to itself and is used by one that may.
//!
//! What the card knows of a queue is in a context in the machine's memory,
//! which it finds by a table ([`memory`]).
//!
//! The card stops a queue whose driver asks for what it thinks malicious: a
//! frame of fewer than 17 bytes, one in more than 8 pieces, or a packet to be
//! cut into pieces of under 64 or over 9,668 bytes. [`Format::I40e`] keeps to
//! that, whatever it is given.
//!
//! FreeBSD's ixl driver with Intel's shared code (BSD-3-Clause) was the
//! reference for the sequences.
//!
//! [`Format::I40e`]: crate::rings::Format::I40e

mod admin;
mod card;
mod firmware;
mod jack;
mod memory;
mod queues;
mod reg;
mod reset;

use radix_hw::Mmio;
use radix_nic::{Delay, Error};

pub use self::card::Card;
use self::card::Place;
use self::firmware::{Capabilities, Firmware, Vsi};
pub use self::jack::Jack;
use self::memory::Memory;
use crate::{Interrupt, Resources};

/// The receive queues that a function has at least, however many share the
/// card.
pub(crate) const RECEIVE_QUEUES: usize = 64;
/// The functions that a card has at most.
const FUNCTIONS: usize = 16;

/// Which controller a card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// The X710, XL710 and XXV710, which differ in their ports alone.
    X710,
    /// The X710 with a 10GBASE-T PHY in it.
    X710Tl,
    /// The X722.
    X722,
}

/// What a port has for a cable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Socket {
    /// An SFP+ or SFP28 cage.
    Sfp,
    /// A QSFP+ cage.
    Qsfp,
    /// A copper jack.
    Copper,
    /// None: it is wired on the board, or through a backplane.
    Board,
}

/// A controller with its ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mac {
    /// Which one it is.
    pub chip: Chip,
    /// What its ports have.
    pub socket: Socket,
    /// Whether the lights are those of a PHY beside it, which nothing here
    /// tells.
    pub phy_has_lights: bool,
}

/// The cards of the family the driver knows, by device ID.
pub fn identify(device: u16) -> Option<(&'static str, Mac)> {
    use Chip::{X710, X710Tl, X722};
    use Socket::{Board, Copper, Qsfp, Sfp};
    let (name, chip, socket) = match device {
        0x1572 | 0x104e => ("X710 SFP+", X710, Sfp),
        0x1580 | 0x1581 | 0x104f => ("X710 backplane", X710, Board),
        // 0x1583, 0x1584 and 0x1585.
        0x1583..=0x1585 => ("XL710 QSFP+", X710, Qsfp),
        0x1586 | 0x1589 => ("X710 10GBASE-T", X710, Copper),
        0x1587 | 0x1588 => ("XL710 20 Gb/s backplane", X710, Board),
        0x158a => ("XXV710 backplane", X710, Board),
        0x158b => ("XXV710 SFP28", X710, Sfp),
        0x0cf8 => ("X710 on an N3000", X710, Board),
        0x0d58 => ("XXV710 on an N3000", X710, Board),
        0x15ff => ("X710-TL 10GBASE-T", X710Tl, Copper),
        0x101f => ("X710-TL 5GBASE-T", X710Tl, Copper),
        0x0dd2 => ("X710-TL 1000BASE-T", X710Tl, Copper),
        0x37ce => ("X722 backplane", X722, Board),
        0x37cf => ("X722 QSFP+", X722, Qsfp),
        0x37d0 | 0x37d3 => ("X722 SFP+", X722, Sfp),
        0x37d1 => ("X722 1000BASE-T", X722, Copper),
        0x37d2 => ("X722 10GBASE-T", X722, Copper),
        _ => return None,
    };
    let phy_has_lights = matches!(device, 0x1586 | 0x1589);
    Some((name, Mac { chip, socket, phy_has_lights }))
}

/// Resets the card `mac`, a `model`, and sets it running, as
/// [`crate::start`] does for the other families. Its jack, by which its link
/// becomes known, is given to `keep`, which says whether it had room for it.
#[inline(never)]
pub fn start(
    model: &'static str,
    mac: Mac,
    regs: Mmio,
    interrupt: Interrupt,
    fallback_mac: [u8; 6],
    resources: Resources<'_>,
    keep: &mut dyn FnMut(Jack) -> bool,
) -> Result<Card, Error> {
    let Resources { alloc, delay, lanes } = resources;
    if regs.len() < reg::END {
        return Err(Error::Registers);
    }
    if reset::is_in_recovery(&regs) {
        return Err(Error::Device("its firmware is in recovery mode and needs a new NVM"));
    }
    reset::quiet(&regs, delay);
    reset::function(&regs, delay)?;
    let mut firmware = Firmware::new(&regs, mac.chip, alloc, delay)?;
    firmware.leave_pxe_mode(delay);
    let has = firmware.capabilities(delay)?;
    let (function, port) = whose(&regs)?;
    let memory = Memory::new(&regs, function, &has, alloc)?;
    firmware.stop_lldp(delay);
    let own = firmware.address(delay).unwrap_or(fallback_mac);
    let receives = if let Interrupt::Lanes(spread) = interrupt { spread.lanes() } else { 1 };
    if receives > has.receive as usize {
        return Err(Error::Unsupported("so many receive queues"));
    }
    let vsi = take_place(&regs, &mut firmware, (interrupt, receives), own, delay)?;

    let place = Place {
        function,
        port,
        first: has.first as usize,
        queue_set: vsi.queue_set,
        counters: vsi.counters.into(),
    };
    let mut card = Card::new((model, own), regs, memory, place, interrupt, alloc)?;
    // From here on a failure drops the card, which stops it.
    card.fastest = firmware.start_link(delay);
    card.firmware = firmware.nvm_version(delay);
    card.run(lanes, alloc, delay)?;
    let is_kept = give_jack(&card.regs, firmware, vsi, (mac, &has, port), keep);
    is_kept.then_some(card).ok_or(Error::NoMemory)
}

/// Gives `keep` the jack of the port `port`.
// Out of line, as both the card and its jack are large, and the stack is to
// have one of them at a time.
#[inline(never)]
fn give_jack(
    regs: &Mmio,
    firmware: Firmware,
    vsi: Vsi,
    (mac, has, port): (Mac, &Capabilities, usize),
    keep: &mut dyn FnMut(Jack) -> bool,
) -> bool {
    keep(Jack::new(regs, firmware, vsi, mac, has, port))
}

/// Has the function's place in the card's switch take the frames for `own`,
/// for `receives` queues with the vectors of `interrupt`, and the MAC every
/// frame that a card can.
// Out of line: what the firmware is told of the hash is large.
#[inline(never)]
fn take_place(
    regs: &Mmio,
    firmware: &mut Firmware,
    (interrupt, receives): (Interrupt, usize),
    own: [u8; 6],
    delay: &mut Delay<'_>,
) -> Result<Vsi, Error> {
    // The filters for addresses and kinds of frame, and the hash's table.
    firmware.set_filter_bits(reg::PFQF_CTL_0, reg::FILTERS | reg::TABLE_512, delay);
    let vsi = firmware.vsi(receives, delay)?;
    if usize::from(vsi.counters) >= reg::COUNTERS {
        return Err(Error::Device("its counters"));
    }
    firmware.take_usual(vsi.seid, own, delay)?;
    firmware.set_mac(delay)?;
    if let Interrupt::Lanes(spread) = interrupt {
        let is_x722 = firmware.chip() == Chip::X722;
        if is_x722 {
            firmware.set_hash(vsi.number, spread, queues::TABLE, delay)?;
        } else {
            queues::spread(regs, spread);
        }
        for (half, kinds) in queues::hashed(is_x722).into_iter().enumerate() {
            firmware.set_filter_bits(reg::PFQF_HENA + reg::APART * half, kinds, delay);
        }
    }
    Ok(vsi)
}

/// The function's number on the card, and its port.
fn whose(regs: &Mmio) -> Result<(usize, usize), Error> {
    let number = regs.read32(reg::PF_FUNC_RID);
    let has_no_device = regs.read32(reg::GLPCI_CAPSUP) & reg::ARI != 0;
    let function = (number & if has_no_device { 0xff } else { 0x7 }) as usize;
    let port = (regs.read32(reg::PFGEN_PORTNUM) & 0x3) as usize;
    if function < FUNCTIONS { Ok((function, port)) } else { Err(Error::Device("its number")) }
}
