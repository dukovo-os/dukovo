// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ixgbe family: Intel's 10 gigabit controllers, the 82599 (the X520
//! cards, with SFP+ cages or a backplane), the X540 and X550, whose PHYs are
//! copper, 10GBASE-T (their datasheets), and the X552 and X553 inside Xeon D
//! and Atom C3000 processors ([`x550em`]); and the E610, whose firmware runs
//! the link ([`e610`]).
//!
//! Their registers are not the e1000's: the interrupts are the extended
//! ones (EICR), queue 0 is at 0x1000 and 0x6000, the receiver and the
//! transmitter are turned on by RXCTRL and DMATXCTL, and the link is in
//! LINKS. Their descriptors are igb's advanced ones, with the frame's
//! errors in other bits.
//!
//! The 82599's SFP+ cages ([`cage`]) have their modules set up from the NVM's
//! sequences, at the start and when one is put in. When a module does not
//! work, the log names it and what could not be done, and `network optics`
//! shows its memory.
//!
//! The driver stops the card's DMA and resets it (the X540's and X550's
//! with the PHY's semaphore the firmware shares held), tells the firmware
//! a driver has it, and takes the MAC address the card loaded into its
//! first receive address register. The link is the NVM's: the X540's and
//! X550's PHYs negotiate it by themselves, and the 82599 is asked to
//! negotiate it again as its NVM set it up, as iPXE's driver does, where
//! there is no module. Frames are sent with
//! queue 0, and received with it too or with several ([`lanes`]), with one
//! buffer a descriptor, each written back once done. With an MSI the card
//! raises it for queue 0's frames and for link changes, at most 20,000
//! times a second. FreeBSD's ix driver (BSD-3-Clause) was the reference for
//! the sequences.

mod aci;
mod cage;
mod cs4227;
mod e610;
mod hostif;
mod i2c;
mod iosf;
mod mdio;
pub(crate) mod module;
mod nvm;
mod sfp;
mod sync;
mod wires;
mod x550em;

use radix_hw::{Dma, Mmio};
use radix_nic::{Error, Link, MAX_FRAME, VLAN_TAG, wait_for};

use crate::lanes::{self, Layout};
use crate::rings::{Format, Queues, Receiver, Transmitter};
use crate::shared::{self, CTRL_EXT_DRV_LOAD};
use crate::{Card, Interrupt, Lane, Ops, Resources};

use cage::Board;
pub(crate) use cage::Cage;
pub(crate) use e610::read_memory;
use i2c::I2CCTL_82599;
use sync::{PHY_SEMAPHORES, SEMAPHORES, SHARED_I2C_SEMAPHORE, Semaphores, X553_SEMAPHORES};
use wires::Wires;
pub(crate) use x550em::Copper;
pub use x550em::Phy;

/// What the kernel tends on a port, if anything.
#[derive(Clone, Copy, Default)]
pub(crate) enum Tended {
    #[default]
    Nothing,
    /// The driver's own cage, on an 82599 or an X550EM.
    Cage(Cage),
    /// An X552's 10GBASE-T PHY.
    Copper(Copper),
    /// An E610's port, whose firmware is asked.
    Watch(e610::Watch),
}

impl Tended {
    /// The port's link as it was last asked for, where the MAC's registers
    /// do not say it, or say another's.
    pub fn link(&self) -> Option<Link> {
        match self {
            Tended::Watch(watch) => Some(watch.link),
            Tended::Copper(copper) => Some(copper.link),
            Tended::Nothing | Tended::Cage(_) => None,
        }
    }
}

/// What an E610's port has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Port {
    /// An SFP+ cage.
    Cage,
    /// A backplane, 10GBASE-T or SGMII.
    Fixed,
    /// 2.5GBASE-T.
    Copper2500,
}

/// The registers, from the start of BAR 0.
mod reg {
    pub const CTRL: usize = 0x0_0000;
    pub const STATUS: usize = 0x0_0008;
    pub const CTRL_EXT: usize = 0x0_0018;
    pub const LEDCTL: usize = 0x0_0200;
    pub const QPRDC0: usize = 0x0_1430;
    pub const MPC0: usize = 0x0_3fa0;
    pub const EICR: usize = 0x0_0800;
    pub const EITR0: usize = 0x0_0820;
    pub const EIMS: usize = 0x0_0880;
    pub const EIMC: usize = 0x0_0888;
    pub const GPIE: usize = 0x0_0898;
    pub const IVAR0: usize = 0x0_0900;
    pub const RXDCTL0: usize = 0x0_1028;
    pub const SRRCTL0: usize = 0x0_2100;
    pub const RDRXCTL: usize = 0x0_2f00;
    pub const RXPBSIZE0: usize = 0x0_3c00;
    pub const RXCTRL: usize = 0x0_3000;
    pub const HLREG0: usize = 0x0_4240;
    pub const MAXFRS: usize = 0x0_4268;
    pub const AUTOC: usize = 0x0_42a0;
    pub const LINKS: usize = 0x0_42a4;
    pub const AUTOC2: usize = 0x0_42a8;
    pub const DMATXCTL: usize = 0x0_4a80;
    pub const FCTRL: usize = 0x0_5080;
    pub const MRQC: usize = 0x0_5818;
    pub const MPSAR_LO0: usize = 0x0_a600;
    /// Where the receive addresses past the first 16 are, entry `n` at
    /// this and 8 times `n`.
    pub const RAL16: usize = 0x0_a200;
    pub const TXDCTL0: usize = 0x0_6028;
    pub const SECRXCTRL: usize = 0x0_8d00;
    pub const SECRXSTAT: usize = 0x0_8d04;
    /// Past the last register the driver touches: the 82599's and X550's
    /// semaphores, and the X550EM's up to the X553's.
    pub const END: usize = 0x1_0164;
    pub const END_X550EM: usize = 0x1_5f7c;
}

/// Where queue 0's registers start.
const QUEUE_0: Queues = Queues { receive: 0x1000, transmit: 0x6000 };

/// The receive queues and their vectors.
static LANES: Layout = Layout {
    queue: |n| QUEUE_0.receive + 0x40 * n,
    buffers: (|n| reg::SRRCTL0 + 4 * n, SRRCTL | SRRCTL_DROP_EN),
    control: RXDCTL,
    format: Format::Ixgbe,
    descriptors: RECEIVE,
    vector: |n| (n / 2, 2 * (n % 2)),
    vectors: reg::IVAR0,
    interrupts: (reg::GPIE, GPIE_OCD),
    throttle: (reg::EITR0, EITR_LANE),
    unmask: 0x0aa0,
    clear: 0x0810,
    mask: 0x0ad0,
    spread: MRQC_RSS,
    end: reg::END,
};

/// CTRL's bits: the MAC's reset, and the link's with it.
const CTRL_RST: u32 = 1 << 26;
const CTRL_LNK_RST: u32 = 1 << 3;
/// STATUS's LAN ID, which port of the card this is.
const STATUS_LAN_ID_SHIFT: u32 = 2;
/// RXCTRL's receive enable.
const RXEN: u32 = 1 << 0;
/// HLREG0's bits: add the frame check sequence to frames sent, strip it
/// from frames received, take frames as long as MAXFRS says, and pad short
/// frames.
const HLREG0_TXCRCEN: u32 = 1 << 0;
const HLREG0_RXCRCSTRP: u32 = 1 << 1;
const HLREG0_JUMBOEN: u32 = 1 << 2;
const HLREG0_TXPADEN: u32 = 1 << 10;
/// RDRXCTL's bits: strip the frame check sequence, which HLREG0 must say
/// too; the first-packet size of coalescing, cleared; and two bits the
/// datasheet says must be set.
const RDRXCTL_CRCSTRIP: u32 = 1 << 1;
const RDRXCTL_RSCFRSTSIZE: u32 = 0x1f << 17;
const RDRXCTL_RSCACKC: u32 = 1 << 25;
const RDRXCTL_FCOE_WRFIX: u32 = 1 << 26;
/// FCTRL's bits: take broadcasts and every multicast frame.
const FCTRL_MPE: u32 = 1 << 8;
/// FCTRL's bit that takes every unicast frame.
const FCTRL_UPE: u32 = 1 << 9;
const FCTRL_BAM: u32 = 1 << 10;
/// DMATXCTL's transmit enable.
const DMATXCTL_TE: u32 = 1 << 0;
/// SECRXCTRL's bit that holds the receive path, and SECRXSTAT's that
/// says it is held.
const SECRX_DIS: u32 = 1 << 1;
const SECRX_READY: u32 = 1 << 0;
/// AUTOC's restart of autonegotiation, and AUTOC2's bits that keep the
/// link down.
const AUTOC_AN_RESTART: u32 = 1 << 12;
const AUTOC2_LINK_DISABLE: u32 = 0x7 << 28;
/// LINKS's bits: up, its speed, and the X550's other speeds.
const LINKS_UP: u32 = 1 << 30;
const LINKS_SPEED_SHIFT: u32 = 28;
const LINKS_NON_STD: u32 = 1 << 27;
/// The receive packet buffer the X540 and X550 are given, in KiB.
const RX_PACKET_BUFFER_KB: u32 = 384;

/// SRRCTL: advanced descriptors of one buffer of 2 KiB, with the header
/// size Linux gives it.
const SRRCTL: u32 = 0x0200_0000 | (4 << 8) | 2;
/// RXDCTL's and TXDCTL's queue enable bit and thresholds: TXDCTL's
/// prefetch 32 and host 1, and each descriptor written back once done.
const QUEUE_ENABLE: u32 = 1 << 25;
const RXDCTL: u32 = QUEUE_ENABLE;
const TXDCTL: u32 = QUEUE_ENABLE | 32 | (1 << 8) | (1 << 16);
/// The interrupt's causes: queue 0's (vector 0's bit, where IVAR0 puts
/// both its directions) and the link's.
const CAUSES: u32 = (1 << 0) | (1 << 20);
const IVAR0: u32 = 0x8080;
/// At most 20,000 interrupts a second: EITR's interval of 50 us, in 2 us
/// from bit 3, with its counter left alone when it is written.
const EITR: u32 = (25 << 3) | (1 << 31);

/// SRRCTL's bit that drops a frame that finds no free descriptor.
const SRRCTL_DROP_EN: u32 = 1 << 28;
/// At most about 40,000 interrupts a second for a lane, as EITR has it.
const EITR_LANE: u32 = (12 << 3) | (1 << 31);
/// GPIE's bit that has reading EICR clear no more than the other causes.
const GPIE_OCD: u32 = 1 << 5;
/// MRQC's way of picking a queue by the hash alone.
const MRQC_RSS: u32 = 1;

/// How long things take.
const MASTER_US: u32 = 80_000;
const RESET_US: u32 = 10;
const QUEUE_US: u32 = 10_000;
const STEP_US: u32 = 10;

/// The descriptors in each ring: at 10 Gb/s, as much as comes in and goes
/// out in half a millisecond.
const RECEIVE: usize = 512;
const TRANSMIT: usize = 512;
/// The receive queues each card has.
pub(crate) const RECEIVE_QUEUES: usize = 128;

/// Which controller a card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mac {
    /// The 82599 with SFP+ cages, on X520 cards.
    I82599,
    /// The 82599 with a KX4 backplane.
    I82599Kx4,
    /// The X540.
    X540,
    /// The X550.
    X550,
    /// The X552 (X550EM_x).
    X552(Phy),
    /// The X553 (X550EM_a).
    X553(Phy),
    /// The E610.
    E610(Port),
}

impl Mac {
    /// Whether its PHY is the firmware's too, held by the semaphore
    /// around a reset.
    fn shares_phy(self) -> bool {
        !self.is_82599()
    }

    fn is_82599(self) -> bool {
        matches!(self, Mac::I82599 | Mac::I82599Kx4)
    }

    /// What an X552's or X553's port is wired to.
    fn x550em(self) -> Option<Phy> {
        match self {
            Mac::X552(phy) | Mac::X553(phy) => Some(phy),
            _ => None,
        }
    }

    fn semaphores(self) -> Semaphores {
        if matches!(self, Mac::X553(_)) { X553_SEMAPHORES } else { SEMAPHORES }
    }

    /// What is held around a reset of the port: its PHY's bit, and the
    /// wires' where the two ports share them.
    fn reset_mask(self, port: usize) -> u32 {
        match self {
            Mac::X552(Phy::Sfp) => SHARED_I2C_SEMAPHORE,
            Mac::X553(Phy::Sfp | Phy::SfpSfi) => SHARED_I2C_SEMAPHORE | PHY_SEMAPHORES[port],
            _ => PHY_SEMAPHORES[port],
        }
    }
}

/// The cards of the family the driver knows, by device ID.
pub fn identify(device: u16) -> Option<(&'static str, Mac)> {
    Some(match device {
        0x10fb | 0x154d => ("82599ES", Mac::I82599),
        0x1557 => ("82599EN", Mac::I82599),
        0x10f7 => ("82599 KX4", Mac::I82599Kx4),
        0x1528 => ("X540-T2", Mac::X540),
        0x1560 => ("X540-T1", Mac::X540),
        0x1563 => ("X550-T2", Mac::X550),
        0x15d1 => ("X550-T1", Mac::X550),
        0x15aa => ("X552 KX4", Mac::X552(Phy::Kx4)),
        0x15ab => ("X552 KR", Mac::X552(Phy::Kr)),
        0x15ac => ("X552 SFP+", Mac::X552(Phy::Sfp)),
        0x15ad => ("X552 10GBASE-T", Mac::X552(Phy::X557)),
        0x15ae => ("X552 1000BASE-T", Mac::X552(Phy::CopperOne)),
        0x15c2 => ("X553 KR", Mac::X553(Phy::Kr)),
        0x15c3 => ("X553 KR-L", Mac::X553(Phy::KrOneGigabit)),
        0x15c4 => ("X553 SFP+", Mac::X553(Phy::SfpSfi)),
        0x15c6 | 0x15c7 => ("X553 SGMII", Mac::X553(Phy::Sgmii)),
        0x15c8 => ("X553 10GBASE-T", Mac::X553(Phy::X557)),
        0x15ce => ("X553 SFP+", Mac::X553(Phy::Sfp)),
        0x15e4 | 0x15e5 => ("X553 1000BASE-T", Mac::X553(Phy::Firmware)),
        0x57ae => ("E610 backplane", Mac::E610(Port::Fixed)),
        0x57af => ("E610 SFP+", Mac::E610(Port::Cage)),
        0x57b0 => ("E610 10GBASE-T", Mac::E610(Port::Fixed)),
        0x57b1 => ("E610 2.5GBASE-T", Mac::E610(Port::Copper2500)),
        0x57b2 => ("E610 SGMII", Mac::E610(Port::Fixed)),
        _ => return None,
    })
}

/// Resets the card `mac`, a `model`, and sets it running: see
/// [`crate::start`].
#[inline(never)]
pub fn start(
    model: &'static str,
    mac: Mac,
    regs: Mmio,
    interrupt: Interrupt,
    fallback_mac: [u8; 6],
    Resources { alloc, delay, lanes: give }: Resources<'_>,
) -> Result<Card, Error> {
    let end = match mac {
        Mac::X552(_) | Mac::X553(_) => reg::END_X550EM,
        Mac::E610(_) => aci::END,
        _ => reg::END,
    };
    if regs.len() < end {
        return Err(Error::Registers);
    }
    if regs.read32(reg::STATUS) == u32::MAX {
        return Err(Error::Device("its registers read as all ones"));
    }
    reset(&regs, mac, delay)?;
    shared::update(&regs, reg::CTRL_EXT, CTRL_EXT_DRV_LOAD, 0);
    if mac.shares_phy() {
        regs.write32(reg::RXPBSIZE0, RX_PACKET_BUFFER_KB << 10);
    }
    let address = shared::registers_mac(&regs).unwrap_or(fallback_mac);
    shared::set_address(&regs, address);
    // The address belongs to pool 0, the one there is.
    regs.write32(reg::MPSAR_LO0, 1);
    // Frames as long as MAXFRS says, their check sequences added and
    // stripped, short ones padded; every multicast frame and broadcasts;
    // one queue, until lanes are set up.
    set_longest(&regs, MAX_FRAME);
    shared::update(
        &regs,
        reg::HLREG0,
        HLREG0_TXCRCEN | HLREG0_RXCRCSTRP | HLREG0_JUMBOEN | HLREG0_TXPADEN,
        0,
    );
    shared::update(
        &regs,
        reg::RDRXCTL,
        RDRXCTL_CRCSTRIP | RDRXCTL_RSCACKC | RDRXCTL_FCOE_WRFIX,
        RDRXCTL_RSCFRSTSIZE,
    );
    regs.write32(reg::FCTRL, FCTRL_BAM | FCTRL_MPE);
    regs.write32(reg::MRQC, 0);
    let rings = open_queues(&regs, interrupt, alloc, delay, give);
    let rings = rings.inspect_err(|_| (mac.ops().halt)(&regs))?;
    if interrupt == Interrupt::Msi {
        regs.write32(reg::GPIE, 0);
        regs.write32(reg::IVAR0, IVAR0);
        regs.write32(reg::EITR0, EITR);
    }
    receive_on(&regs, mac, delay);
    finish(model, mac, address, regs, rings, interrupt, delay)
}

/// Sets up the queues: the transmit queue, and one receive queue or the
/// lanes' own.
#[inline(never)]
fn open_queues(
    regs: &Mmio,
    interrupt: Interrupt,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut dyn FnMut(u32),
    give: &mut dyn FnMut(Lane) -> bool,
) -> Result<(Option<Receiver>, Transmitter), Error> {
    let receiver = match interrupt {
        Interrupt::Lanes(spread) => {
            lanes::open(regs, &LANES, spread, give, alloc, delay).map(|()| None)?
        }
        Interrupt::Polled | Interrupt::Msi => Some(receive_queue(regs, alloc, delay)?),
    };
    Ok((receiver, transmit_queue(regs, alloc, delay)?))
}

/// Brings the link up and makes the card of what [`start`] set up: apart
/// from it, so that neither's stack frame is large.
#[inline(never)]
fn finish(
    model: &'static str,
    mac: Mac,
    address: [u8; 6],
    regs: Mmio,
    rings: (Option<Receiver>, Transmitter),
    interrupt: Interrupt,
    delay: &mut dyn FnMut(u32),
) -> Result<Card, Error> {
    let mut tended = Tended::Nothing;
    set_link_up(&regs, mac, &mut tended, delay).inspect_err(|_| (mac.ops().halt)(&regs))?;
    unmask(&regs, interrupt);
    let mut card = Card::new(model, address, regs, rings, interrupt, mac.ops());
    card.filters = Some(&FILTERS);
    card.told = tended.link();
    card.tended = tended;
    card.unmask_room = LANES.unmask;
    Ok(card)
}

/// Has the causes acknowledged so far raise the card's interrupts.
fn unmask(regs: &Mmio, interrupt: Interrupt) {
    let _ = regs.read32(reg::EICR);
    match interrupt {
        Interrupt::Polled => {}
        Interrupt::Msi => regs.write32(reg::EIMS, CAUSES),
        Interrupt::Lanes(spread) => lanes::unmask(regs, &LANES, spread),
    }
}

/// Turns the receiver on, with the security block's receive path held
/// meanwhile on those that have one.
fn receive_on(regs: &Mmio, mac: Mac, delay: &mut dyn FnMut(u32)) {
    let secured = mac.x550em().is_none();
    if secured {
        shared::update(regs, reg::SECRXCTRL, SECRX_DIS, 0);
        let held = || regs.read32(reg::SECRXSTAT) & SECRX_READY != 0;
        let _ = wait_for(delay, QUEUE_US, STEP_US, held);
    }
    shared::update(regs, reg::RXCTRL, RXEN, 0);
    if secured {
        shared::update(regs, reg::SECRXCTRL, 0, SECRX_DIS);
    }
}

/// Sets up what the MAC does not do by itself to bring the link up, and
/// says in `tended` what of it is to be tended: in place, and out of line,
/// for the kernel's stack.
#[inline(never)]
fn set_link_up(
    regs: &Mmio,
    mac: Mac,
    tended: &mut Tended,
    mut delay: &mut dyn FnMut(u32),
) -> Result<(), Error> {
    if let Some(phy) = mac.x550em() {
        let x553 = matches!(mac, Mac::X553(_));
        let port = x550em::Wired { phy, x553, semaphores: mac.semaphores(), number: port(regs) };
        return x550em::setup(regs, &port, tended, &mut delay);
    }
    if let Mac::E610(port) = mac {
        *tended = Tended::Watch(e610::Watch::start(regs, port == Port::Cage, &mut delay)?);
        return Ok(());
    }
    let mut full = false;
    if mac == Mac::I82599 {
        let number = port(regs);
        let wires = Wires {
            pins: &I2CCTL_82599,
            semaphores: SEMAPHORES,
            mask: PHY_SEMAPHORES[number],
            multiplexed: false,
        };
        let board = Board::I82599 { autoc: sfp::autoc(regs) };
        let cage = Cage::new(regs, number, wires, board, &mut delay);
        full = cage.is_full();
        *tended = Tended::Cage(cage);
    }
    if mac.is_82599() && !full {
        // The link as the NVM set it up, negotiated again.
        shared::update(regs, reg::AUTOC, AUTOC_AN_RESTART, 0);
    }
    Ok(())
}

/// Sets up receive queue 0, off meanwhile, and turns it on.
#[inline(never)]
fn receive_queue(
    regs: &Mmio,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut dyn FnMut(u32),
) -> Result<Receiver, Error> {
    regs.write32(reg::RXDCTL0, 0);
    let queue = QUEUE_0.receive;
    let mut receiver = Receiver::new(regs, queue, Format::Ixgbe, RECEIVE, None, alloc)?;
    regs.write32(reg::SRRCTL0, SRRCTL);
    regs.write32(reg::RXDCTL0, RXDCTL);
    if !wait_for(delay, QUEUE_US, STEP_US, || regs.read32(reg::RXDCTL0) & QUEUE_ENABLE != 0) {
        return Err(Error::Timeout("turning its receive queue on"));
    }
    receiver.flush();
    Ok(receiver)
}

/// Sets up transmit queue 0, off meanwhile, and turns it on: the
/// transmitter's DMA first, as the datasheet has it.
#[inline(never)]
fn transmit_queue(
    regs: &Mmio,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut dyn FnMut(u32),
) -> Result<Transmitter, Error> {
    regs.write32(reg::TXDCTL0, 0);
    let queue = QUEUE_0.transmit;
    let transmitter = Transmitter::new(regs, queue, Format::Ixgbe, TRANSMIT, None, alloc)?;
    shared::update(regs, reg::DMATXCTL, DMATXCTL_TE, 0);
    regs.write32(reg::TXDCTL0, TXDCTL);
    if !wait_for(delay, QUEUE_US, STEP_US, || regs.read32(reg::TXDCTL0) & QUEUE_ENABLE != 0) {
        return Err(Error::Timeout("turning its transmit queue on"));
    }
    Ok(transmitter)
}

/// The family's receive addresses: 128 on each card (`IXGBE_82599_RAR_ENTRIES`
/// and the X540's and X550's), the first 16 where the e1000 family has
/// them and the rest from 0xa200, each in pool 0; and FCTRL.UPE past them.
static FILTERS: shared::Filters = shared::Filters {
    entries: 128,
    ral: |n| if n < 16 { shared::reg::RAL0 + 8 * n } else { reg::RAL16 + 8 * n },
    pool: Some(|n| reg::MPSAR_LO0 + 8 * n),
    promiscuous: (reg::FCTRL, FCTRL_UPE),
};

static OPS: Ops = Ops {
    icr: reg::EICR,
    link,
    halt,
    set_longest: Some(set_longest),
    ledctl: Some(reg::LEDCTL),
    fastest: 10_000,
    missed,
};
static OPS_SHARED_PHY: Ops = Ops { halt: halt_shared_phy, ..OPS };
/// The X552's ports of 1 Gb/s.
static OPS_X552_ONE: Ops = Ops { fastest: 1_000, ..OPS_SHARED_PHY };
static OPS_X553: Ops = Ops { halt: halt_x553, ..OPS };
static OPS_X553_ONE: Ops = Ops { fastest: 1_000, ..OPS_X553 };
/// The E610's lights are not LEDCTL's.
static OPS_E610: Ops = Ops { ledctl: None, ..OPS_SHARED_PHY };
static OPS_E610_2500: Ops = Ops { fastest: 2_500, ..OPS_E610 };

impl Mac {
    fn ops(self) -> &'static Ops {
        match self {
            Mac::I82599 | Mac::I82599Kx4 => &OPS,
            Mac::X552(Phy::CopperOne) => &OPS_X552_ONE,
            Mac::X553(Phy::KrOneGigabit | Phy::Sgmii | Phy::Firmware) => &OPS_X553_ONE,
            Mac::X553(_) => &OPS_X553,
            Mac::E610(Port::Copper2500) => &OPS_E610_2500,
            Mac::E610(_) => &OPS_E610,
            Mac::X540 | Mac::X550 | Mac::X552(_) => &OPS_SHARED_PHY,
        }
    }
}

/// The frames that found no room: in the card's buffers for each of its
/// eight traffic classes, or in their queue, all of which count in the first
/// of the queues' counters after a reset.
fn missed(regs: &Mmio, _lanes: usize) -> u32 {
    let of_classes = (0..8).map(|class| regs.read32(reg::MPC0 + 4 * class));
    of_classes.fold(regs.read32(reg::QPRDC0), u32::saturating_add)
}

/// Has the card drop frames longer than `bytes`, in MAXFRS's upper half.
/// It counts the check sequence but not a VLAN tag, each of 4 bytes, so the
/// number is the same.
fn set_longest(regs: &Mmio, bytes: usize) {
    const { assert!(shared::CHECK_SEQUENCE == VLAN_TAG) };
    regs.write32(reg::MAXFRS, (bytes as u32) << 16);
}

/// The link, as LINKS says: always full duplex.
fn link(regs: &Mmio) -> Link {
    let links = regs.read32(reg::LINKS);
    let up = links & LINKS_UP != 0 && links != u32::MAX;
    let other = links & LINKS_NON_STD != 0;
    let mbps = match ((links >> LINKS_SPEED_SHIFT) & 3, other) {
        (3, _) => 10_000,
        (2, false) => 1_000,
        (2, true) => 2_500,
        (1, false) => 100,
        (1, true) => 5_000,
        _ => 10,
    };
    Link { up, mbps: if up { mbps } else { 0 }, full_duplex: up }
}

/// Stops the card: interrupts, receiver and queues off, the card given
/// back to its firmware, then a reset, which stops its DMA.
fn halt(regs: &Mmio) {
    quiet(regs);
    shared::update(regs, reg::CTRL, CTRL_RST, 0);
}

/// Stops an X540, X550 or X552, its reset made with the PHY's semaphore
/// held as at the start, but without waiting for it: a card being stopped is
/// not waited on, and the semaphore is only looked at a few hundred times.
fn halt_shared_phy(regs: &Mmio) {
    halt_holding(regs, SEMAPHORES);
}

/// The same for an X553, whose semaphores are elsewhere.
fn halt_x553(regs: &Mmio) {
    halt_holding(regs, X553_SEMAPHORES);
}

fn halt_holding(regs: &Mmio, semaphores: Semaphores) {
    quiet(regs);
    let mut no_wait = |_| {};
    let phy = PHY_SEMAPHORES[port(regs)];
    let held = semaphores.take(regs, phy, &mut no_wait);
    shared::update(regs, reg::CTRL, CTRL_RST, 0);
    if held {
        semaphores.give(regs, phy, &mut no_wait);
    }
}

/// Turns the card's interrupts, receiver, queues and transmit DMA off,
/// and gives it back to its firmware.
fn quiet(regs: &Mmio) {
    regs.write32(reg::EIMC, u32::MAX);
    shared::update(regs, reg::RXCTRL, 0, RXEN);
    regs.write32(reg::RXDCTL0, 0);
    regs.write32(reg::TXDCTL0, 0);
    shared::update(regs, reg::DMATXCTL, 0, DMATXCTL_TE);
    shared::update(regs, reg::CTRL_EXT, 0, CTRL_EXT_DRV_LOAD);
}

/// Which port of the card the registers are of.
fn port(regs: &Mmio) -> usize {
    ((regs.read32(reg::STATUS) >> STATUS_LAN_ID_SHIFT) & 1) as usize
}

/// Stops the card and resets it, as FreeBSD's driver does: its
/// receiver, interrupts and queues off, its DMA stopped, then the MAC
/// reset, and the link with it if the link is down; the reset clears
/// itself.
#[inline(never)]
fn reset(regs: &Mmio, mac: Mac, delay: &mut dyn FnMut(u32)) -> Result<(), Error> {
    shared::update(regs, reg::RXCTRL, 0, RXEN);
    regs.write32(reg::EIMC, u32::MAX);
    let _ = regs.read32(reg::EICR);
    regs.write32(reg::RXDCTL0, 0);
    regs.write32(reg::TXDCTL0, 0);
    delay(2_000);
    let _ = shared::stop_dma(regs, MASTER_US, delay);
    let mask = mac.reset_mask(port(regs));
    let held = mac.shares_phy() && mac.semaphores().take(regs, mask, delay);
    // The X540's and X550's PHYs are not to be reset with the link.
    let resets_link = mac.is_82599() || mac.x550em().is_some();
    let link_reset = resets_link && regs.read32(reg::LINKS) & LINKS_UP == 0;
    let bits = if link_reset { CTRL_LNK_RST } else { CTRL_RST };
    shared::update(regs, reg::CTRL, bits, 0);
    if held {
        mac.semaphores().give(regs, mask, delay);
    }
    let reset = CTRL_RST | CTRL_LNK_RST;
    let done = wait_for(delay, RESET_US, 1, || regs.read32(reg::CTRL) & reset == 0);
    delay(if mac.shares_phy() { 100_000 } else { 50_000 });
    if !done {
        return Err(Error::Timeout("resetting"));
    }
    if mac.is_82599() {
        shared::update(regs, reg::AUTOC2, 0, AUTOC2_LINK_DISABLE);
    }
    regs.write32(reg::EIMC, u32::MAX);
    let _ = regs.read32(reg::EICR);
    Ok(())
}
