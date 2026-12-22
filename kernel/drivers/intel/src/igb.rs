// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The igb family: Intel's 82576, 82580, I350, I210 and I211 gigabit
//! controllers on PCI Express (their datasheets), copper ones only: the
//! 82576 is what QEMU emulates as its `igb`, the I350 is on many
//! servers' cards, and the I210 and I211 on many boards.
//!
//! The driver stops the card's DMA and resets it, waits for it to read
//! its NVM and its firmware to configure it, refuses one whose link is
//! not copper, and tells the firmware a driver has it. It powers the PHY
//! up, holding the PHY's semaphore the firmware shares (SW_FW_SYNC),
//! takes the MAC address the card loaded into its first receive address
//! register, and programs it as its one unicast address, taking every
//! multicast frame and broadcasts. It sends with queue 0, and receives
//! with it too or with several ([`lanes`]), with advanced descriptors of
//! one buffer each ([`rings`](crate::rings)), each written back as soon as
//! it is done. With an MSI, the card is left out of its MSI-X mode and
//! raises it, as the e1000 family does, for frames received and sent and
//! for link changes, at most 20,000 times a second.

use radix_hw::{Dma, Mmio};
use radix_nic::{Error, MAX_FRAME, wait_for};

use crate::lanes::{self, Layout};
use crate::rings::{self, Format, Receiver, Transmitter};
use crate::shared::{self, CAUSES, EECD_AUTO_RD, ctrl, rctl, status, tctl};
use crate::{Card, Interrupt, Ops, Resources};

/// What sets a family that grew out of igb's apart, as igc's I225 and
/// I226 did ([`crate::igc`]): their registers are igb's but for these.
pub(crate) struct Family {
    /// The interrupt cause, mask set and mask clear registers.
    pub icr: usize,
    pub ims: usize,
    pub imc: usize,
    /// CTRL's bit that resets the MAC.
    pub reset: u32,
    /// The internal PHY's address on MDIO.
    pub phy: u32,
    /// Whether the card's firmware says when it has configured each
    /// port, and CTRL_EXT says whether its link is copper: igb's do.
    pub firmware_ports: bool,
    /// How the running card is driven.
    pub ops: &'static Ops,
    /// Where its receive queues and their vectors are.
    pub lanes: &'static Layout,
}

/// The igb family's.
static IGB: Family = Family {
    icr: reg::ICR,
    ims: reg::IMS,
    imc: reg::IMC,
    reset: ctrl::RST,
    phy: shared::INTERNAL_PHY,
    firmware_ports: true,
    ops: &OPS,
    lanes: &LANES,
};

/// The 82576's, whose vectors are in other places in IVAR.
static I82576: Family = Family { lanes: &LANES_82576, ..IGB };

/// The queues and vectors of the 82580 and later, igc's among them.
pub(crate) static LANES: Layout = Layout {
    queue: |n| if n < 4 { 0x2800 + 0x100 * n } else { 0xc000 + 0x40 * n },
    buffers: (|n| (LANES.queue)(n) + 0x0c, SRRCTL | SRRCTL_DROP_EN),
    control: RXDCTL,
    format: Format::Advanced,
    descriptors: RECEIVE,
    vector: |n| (n / 2, 2 * (n % 2)),
    vectors: reg::IVAR0,
    interrupts: (reg::GPIE, GPIE_NSICR),
    throttle: (reg::EITR0, EITR_LANE),
    unmask: 0x1524,
    clear: 0x152c,
    mask: 0x1530,
    spread: MRQC_RSS,
    end: 0xc200,
};
static LANES_82576: Layout = Layout { vector: |n| (n, 0), ..LANES };

/// The registers, from the start of BAR 0.
mod reg {
    pub use crate::shared::reg::*;
    pub const EEMNGCTL: usize = 0x1010;
    pub const GPIE: usize = 0x1514;
    pub const RLPML: usize = 0x5004;
    pub const EITR0: usize = 0x1680;
    pub const IVAR0: usize = 0x1700;
    pub const SRRCTL0: usize = 0x280c;
    pub const RXDCTL0: usize = 0x2828;
    pub const TXDCTL0: usize = 0x3828;
    pub const SW_FW_SYNC: usize = 0x5b5c;
    /// The last register the driver touches, and its size.
    pub const END: usize = SW_FW_SYNC + 4;
}

/// CTRL_EXT's link mode: the PHY inside, on copper, is 0.
const LINK_MODE: u32 = 3 << 22;
/// EEMNGCTL's bit that says the firmware configured port 0; port 1's is
/// the next, and so on. The I210 and I211 have one port.
const CFG_DONE_PORT_0: u32 = 1 << 18;
/// SWSM's bits: software's semaphore, and the one it shares with the
/// firmware.
const SWSM_SMBI: u32 = 1 << 0;
const SWSM_SWESMBI: u32 = 1 << 1;
/// SW_FW_SYNC's bit for each port's PHY, software's; the firmware's is
/// 16 bits higher.
const PHY_SEMAPHORES: [u32; 4] = [0x02, 0x04, 0x20, 0x40];

/// SRRCTL: advanced descriptors of one buffer, of 2 KiB (in KiB), with
/// the header size Linux gives it (in 64 bytes, from bit 8), which one
/// buffer does not use.
const SRRCTL: u32 = 0x0200_0000 | (4 << 8) | 2;
/// RXDCTL's and TXDCTL's queue enable bit, and the thresholds: prefetch
/// when 8 descriptors are left, at least 8 (1 to send) at a time, and
/// write each back once it is done (WTHRESH 1), so that a polled card's
/// frames do not wait for more.
const QUEUE_ENABLE: u32 = 1 << 25;
const RXDCTL: u32 = QUEUE_ENABLE | 8 | (8 << 8) | (1 << 16);
const TXDCTL: u32 = QUEUE_ENABLE | 8 | (1 << 8) | (1 << 16);
/// At most 20,000 interrupts a second: EITR's interval, in microseconds
/// from bit 2, with its counter left alone when it is written.
const EITR: u32 = (50 << 2) | (1 << 31);
/// SRRCTL's bit that drops a frame that finds no free descriptor.
const SRRCTL_DROP_EN: u32 = 1 << 31;
/// Where among a queue's registers it counts the frames it dropped.
const RQDPC: usize = 0x30;
/// At most 40,000 interrupts a second for a lane, as EITR has it.
const EITR_LANE: u32 = (25 << 2) | (1 << 31);
/// GPIE's bit that has reading ICR leave the other causes alone.
const GPIE_NSICR: u32 = 1 << 0;
/// MRQC's way of picking a queue by the hash alone.
const MRQC_RSS: u32 = 2;
/// IVAR0: queue 0's receive and transmit causes raise the interrupt.
const IVAR0: u32 = 0x8080;

/// How long things take.
const MASTER_US: u32 = 80_000;
const AUTO_READ_US: u32 = 10_000;
const CFG_DONE_US: u32 = 100_000;
const SEMAPHORE_US: u32 = 10_000;
const QUEUE_US: u32 = 10_000;
const STEP_US: u32 = 10;

/// The descriptors in each ring.
const RECEIVE: usize = 256;
const TRANSMIT: usize = 256;

/// Which controller a card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mac {
    /// The 82576, which QEMU emulates as its igb.
    I82576,
    /// The 82580.
    I82580,
    /// The I350.
    I350,
    /// The I210.
    I210,
    /// The I211.
    I211,
}

/// The copper cards of the family, by device ID.
pub fn identify(device: u16) -> Option<(&'static str, Mac)> {
    Some(match device {
        0x10c9 | 0x10e8 | 0x1526 => ("82576", Mac::I82576),
        0x150a => ("82576NS", Mac::I82576),
        0x150e | 0x1516 => ("82580", Mac::I82580),
        0x1521 => ("I350", Mac::I350),
        0x1533 | 0x1534 | 0x1535 | 0x157b => ("I210", Mac::I210),
        0x1539 => ("I211", Mac::I211),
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
    resources: Resources<'_>,
) -> Result<Card, Error> {
    // The I210 and I211 have one port, whose firmware says so as port 0's.
    let single_port = matches!(mac, Mac::I210 | Mac::I211);
    let family = if mac == Mac::I82576 { &I82576 } else { &IGB };
    let mut started =
        start_family(family, model, single_port, regs, interrupt, fallback_mac, resources);
    // Where it is, as a card is large and the stack is to have one.
    if let Ok(card) = &mut started {
        card.filters = Some(mac.filters());
    }
    started
}

/// Resets a card of `family`, a `model`, and sets it running: see
/// [`crate::start`]. `single_port` says whether its firmware calls its
/// one port port 0, whatever its PCI function.
pub(crate) fn start_family(
    family: &Family,
    model: &'static str,
    single_port: bool,
    regs: Mmio,
    interrupt: Interrupt,
    fallback_mac: [u8; 6],
    Resources { alloc, delay, lanes: give }: Resources<'_>,
) -> Result<Card, Error> {
    if regs.len() < reg::END.max(family.imc + 4) {
        return Err(Error::Registers);
    }
    if regs.read32(reg::STATUS) == u32::MAX {
        return Err(Error::Device("its registers read as all ones"));
    }
    reset(&regs, family, single_port, delay);
    if family.firmware_ports && regs.read32(reg::CTRL_EXT) & LINK_MODE != 0 {
        return Err(Error::Unsupported("links other than copper"));
    }
    // The card's firmware leaves it to the driver from here.
    shared::update(&regs, reg::CTRL_EXT, shared::CTRL_EXT_DRV_LOAD, 0);
    shared::set_up_link(&regs);
    let port = ((regs.read32(reg::STATUS) >> status::FUNC_SHIFT) & 3) as usize;
    let phy = PHY_SEMAPHORES[port];
    if take_semaphore(&regs, phy, delay) {
        shared::power_up_phy(&regs, family.phy, delay);
        give_semaphore(&regs, phy, delay);
    }
    let address = shared::registers_mac(&regs).unwrap_or(fallback_mac);
    shared::set_address(&regs, address);
    let opened = match interrupt {
        Interrupt::Lanes(spread) => {
            lanes::open(&regs, family.lanes, spread, give, alloc, delay).map(|()| None)
        }
        Interrupt::Polled | Interrupt::Msi => receive_queue(&regs, alloc, delay).map(Some),
    };
    let rings = opened.and_then(|receiver| Ok((receiver, transmit_queue(&regs, alloc, delay)?)));
    let rings = rings.inspect_err(|_| (family.ops.halt)(&regs))?;
    if interrupt == Interrupt::Msi {
        regs.write32(reg::GPIE, 0);
        regs.write32(reg::IVAR0, IVAR0);
        regs.write32(reg::EITR0, EITR);
    }
    regs.write32(reg::TCTL, tctl::EN | tctl::PSP | tctl::CT | tctl::COLD | tctl::RTLC);
    // Long frames are always allowed, and RLPML says how long.
    set_longest(&regs, MAX_FRAME);
    regs.write32(reg::RCTL, rctl::EN | rctl::BAM | rctl::MPE | rctl::SECRC | rctl::LPE);
    let _ = regs.read32(family.icr);
    match interrupt {
        Interrupt::Polled => {}
        Interrupt::Msi => regs.write32(family.ims, CAUSES),
        Interrupt::Lanes(spread) => lanes::unmask(&regs, family.lanes, spread),
    }
    let mut card = Card::new(model, address, regs, rings, interrupt, family.ops);
    card.unmask_room = family.lanes.unmask;
    Ok(card)
}

/// Has the card drop frames longer than `bytes`: RLPML counts the check
/// sequence too, and a VLAN tag. It may be written while frames come in.
pub(crate) fn set_longest(regs: &Mmio, bytes: usize) {
    regs.write32(reg::RLPML, (bytes + shared::CHECK_SEQUENCE) as u32);
}

/// Sets up receive queue 0, off meanwhile, and turns it on.
// Out of line, as the ring is large: its caller's stack has one copy of it.
#[inline(never)]
fn receive_queue(
    regs: &Mmio,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut dyn FnMut(u32),
) -> Result<Receiver, Error> {
    regs.write32(reg::RXDCTL0, 0);
    let queue = rings::EM.receive;
    let mut receiver = Receiver::new(regs, queue, Format::Advanced, RECEIVE, None, alloc)?;
    regs.write32(reg::SRRCTL0, SRRCTL);
    regs.write32(reg::RXDCTL0, RXDCTL);
    if !wait_for(delay, QUEUE_US, STEP_US, || regs.read32(reg::RXDCTL0) & QUEUE_ENABLE != 0) {
        return Err(Error::Timeout("turning its receive queue on"));
    }
    receiver.flush();
    Ok(receiver)
}

/// Sets up transmit queue 0, off meanwhile, and turns it on.
fn transmit_queue(
    regs: &Mmio,
    alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    delay: &mut dyn FnMut(u32),
) -> Result<Transmitter, Error> {
    regs.write32(reg::TXDCTL0, 0);
    let queue = rings::EM.transmit;
    let transmitter = Transmitter::new(regs, queue, Format::Advanced, TRANSMIT, None, alloc)?;
    regs.write32(reg::TXDCTL0, TXDCTL);
    if !wait_for(delay, QUEUE_US, STEP_US, || regs.read32(reg::TXDCTL0) & QUEUE_ENABLE != 0) {
        return Err(Error::Timeout("turning its transmit queue on"));
    }
    Ok(transmitter)
}

/// How many receive addresses each card has, as Intel's shared code
/// counts them (`E1000_RAR_ENTRIES_82576` and the others): their entries
/// past the first 16 are at 0x54e0 ([`shared::ral`]).
static FILTERS_16: shared::Filters = filters(16);
static FILTERS_24: shared::Filters = filters(24);
static FILTERS_32: shared::Filters = filters(32);

/// The family's receive addresses, `entries` of them, and RCTL.UPE past
/// them.
const fn filters(entries: usize) -> shared::Filters {
    shared::Filters {
        entries,
        ral: shared::ral,
        pool: None,
        promiscuous: (reg::RCTL, shared::rctl::UPE),
    }
}

impl Mac {
    /// How many receive queues it has.
    pub(crate) fn lanes(self) -> usize {
        match self {
            Mac::I82576 => 16,
            Mac::I82580 | Mac::I350 => 8,
            Mac::I210 => 4,
            Mac::I211 => 2,
        }
    }

    /// Its receive addresses.
    fn filters(self) -> &'static shared::Filters {
        match self {
            Mac::I82576 | Mac::I82580 => &FILTERS_24,
            Mac::I350 => &FILTERS_32,
            Mac::I210 | Mac::I211 => &FILTERS_16,
        }
    }
}

/// The igc family's: 16 (`IGC_RAR_ENTRIES`).
pub(crate) static IGC_FILTERS: shared::Filters = filters(16);

static OPS: Ops = Ops {
    icr: reg::ICR,
    link: shared::link,
    halt,
    set_longest: Some(set_longest),
    ledctl: Some(shared::reg::LEDCTL),
    fastest: 1_000,
    missed,
};

/// The frames that found no room: in the card's buffer, or in their lane's
/// queue. The I210's and I225's counters of the latter start again when they
/// are written, and the others' when they are read.
pub(crate) fn missed(regs: &Mmio, lanes: usize) -> u32 {
    let of_lanes = (0..lanes).map(|lane| {
        let counter = (LANES.queue)(lane) + RQDPC;
        let count = regs.read32(counter);
        regs.write32(counter, 0);
        count
    });
    of_lanes.fold(regs.read32(shared::reg::MPC), u32::saturating_add)
}

fn halt(regs: &Mmio) {
    halt_family(regs, &IGB);
}

/// Stops a card of `family`: interrupts and queues off, the card given
/// back to its firmware, then a reset, which stops its DMA.
pub(crate) fn halt_family(regs: &Mmio, family: &Family) {
    regs.write32(family.imc, u32::MAX);
    regs.write32(reg::RCTL, 0);
    regs.write32(reg::TCTL, 0);
    regs.write32(reg::RXDCTL0, 0);
    regs.write32(reg::TXDCTL0, 0);
    shared::update(regs, reg::CTRL_EXT, 0, shared::CTRL_EXT_DRV_LOAD);
    shared::update(regs, reg::CTRL, family.reset, 0);
}

/// Resets the card, its interrupts off and its DMA stopped first, and
/// waits for it to read its NVM and, on igb's, for its firmware to
/// configure it. None of these is waited for in vain: a card without an
/// NVM, or whose firmware does not say, goes on, as FreeBSD's and
/// Linux's drivers do.
fn reset(regs: &Mmio, family: &Family, single_port: bool, delay: &mut dyn FnMut(u32)) {
    let _ = shared::stop_dma(regs, MASTER_US, delay);
    regs.write32(family.imc, u32::MAX);
    regs.write32(reg::RCTL, 0);
    regs.write32(reg::TCTL, tctl::PSP);
    let _ = regs.read32(reg::STATUS);
    delay(10_000);
    shared::update(regs, reg::CTRL, family.reset, 0);
    // The reset takes a few microseconds; the card must not be touched
    // meanwhile.
    delay(5_000);
    let _ = wait_for(delay, AUTO_READ_US, STEP_US, || regs.read32(reg::EECD) & EECD_AUTO_RD != 0);
    if family.firmware_ports {
        let port =
            if single_port { 0 } else { (regs.read32(reg::STATUS) >> status::FUNC_SHIFT) & 3 };
        let done = CFG_DONE_PORT_0 << port;
        let _ = wait_for(delay, CFG_DONE_US, 1_000, || regs.read32(reg::EEMNGCTL) & done != 0);
    }
    regs.write32(family.imc, u32::MAX);
    let _ = regs.read32(family.icr);
}

/// Takes the hardware semaphore that guards SW_FW_SYNC: software's bit,
/// which reading sets, then the one shared with the firmware.
fn take_hardware_semaphore(regs: &Mmio, delay: &mut dyn FnMut(u32)) -> bool {
    if !wait_for(delay, SEMAPHORE_US, 50, || regs.read32(reg::SWSM) & SWSM_SMBI == 0) {
        return false;
    }
    let had = wait_for(delay, SEMAPHORE_US, 50, || {
        shared::update(regs, reg::SWSM, SWSM_SWESMBI, 0);
        regs.read32(reg::SWSM) & SWSM_SWESMBI != 0
    });
    if !had {
        give_hardware_semaphore(regs);
    }
    had
}

fn give_hardware_semaphore(regs: &Mmio) {
    shared::update(regs, reg::SWSM, 0, SWSM_SMBI | SWSM_SWESMBI);
}

/// Takes `mask`'s resource from the firmware, through SW_FW_SYNC:
/// whether it was had.
fn take_semaphore(regs: &Mmio, mask: u32, delay: &mut dyn FnMut(u32)) -> bool {
    for _ in 0..200 {
        if !take_hardware_semaphore(regs, delay) {
            return false;
        }
        let sync = regs.read32(reg::SW_FW_SYNC);
        if sync & (mask | (mask << 16)) == 0 {
            regs.write32(reg::SW_FW_SYNC, sync | mask);
            give_hardware_semaphore(regs);
            return true;
        }
        give_hardware_semaphore(regs);
        delay(5_000);
    }
    false
}

/// Gives `mask`'s resource back to the firmware.
fn give_semaphore(regs: &Mmio, mask: u32, delay: &mut dyn FnMut(u32)) {
    // Taken even if it cannot be had: the bit must go.
    let had = take_hardware_semaphore(regs, delay);
    shared::update(regs, reg::SW_FW_SYNC, 0, mask);
    if had {
        give_hardware_semaphore(regs);
    }
}
