// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Intel's Ethernet controllers (ADR 0197): the PCI cards and the chips
//! on motherboards that FreeBSD's em, igb, igc and ix drivers drive, and
//! Linux's e1000, e1000e, igb, igc and ixgbe.
//!
//! - [`em`]: the 8254x gigabit controllers (Linux's e1000), which QEMU,
//!   VirtualBox and VMware emulate as their `e1000`, and the PCI Express
//!   82571, 82572, 82573, 82574 and 82583 (e1000e's), which QEMU emulates
//!   as `e1000e`. Their descriptors are the legacy 16-byte ones.
//! - [`igb`]: the 82576 (which QEMU emulates as its `igb`), 82580, I350,
//!   I210 and I211, on servers' cards and many boards, with advanced
//!   descriptors.
//! - [`igc`]: the I225 and I226, at up to 2.5 Gb/s, on igb's code with
//!   the few registers that moved.
//! - [`ixgbe`]: the 10 gigabit 82599, X540, X550, X552, X553 and E610,
//!   with registers of their own and igb's advanced descriptors.
//! - [`i40e`]: the X710, XL710, XXV710 and X722, at 10 to 40 gigabits,
//!   whose firmware does most of it, with descriptors of their own.
//! - [`pch`]: the Ethernet in Intel's chipsets, the 82579, the I217 and
//!   I218, and the I219 from Sunrise Point to Nova Lake, a MAC in the
//!   chipset with a PHY of its own beside it, which Intel's management
//!   engine may share; e1000's legacy descriptors.
//!
//! Each driver is written from Intel's datasheets, with FreeBSD's drivers
//! (BSD-3-Clause, Intel's shared code) as the reference for the sequences
//! and errata the datasheets leave to their specification updates
//! (credits/freebsd-network-drivers.md). Each card is driven with one
//! transmit queue and one receive queue, or, on igb, igc, ixgbe and i40e,
//! several ([`lanes`], ADR 0675), its frames copied through
//! [`radix_nic::Slots`]. Those four also make and check the checksums of
//! TCP and UDP, and cut long TCP packets (ADR 0674). A card has one
//! interrupt for everything, or one for each receive queue, or none, polled,
//! when the kernel has none for it.
//!
//! [`identify`] says whether a PCI function is one of them, and [`start`]
//! resets it and sets it running; [`pch::start`] the chips in the
//! chipset, which need more of the machine, and [`i40e::start`] that family,
//! whose jack comes with the card.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod em;
pub mod i40e;
pub mod igb;
pub mod igc;
pub mod ixgbe;
mod jack;
mod lanes;
pub mod pch;
mod rings;
mod shared;

use radix_hw::{Dma, Mmio};
pub use radix_nic::Interrupt;
use radix_nic::{
    Error, Errors, Filtered, Info, Link, MAX_FRAME, Nic, Offloads, Receive, Spread, Taken, Work,
};

pub use crate::jack::Jack;
pub use crate::lanes::Lane;
use crate::rings::{Receiver, Transmitter};

/// Intel's PCI vendor ID.
pub const VENDOR: u16 = 0x8086;

/// A card the drivers know, from its device ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// What Intel calls it.
    pub name: &'static str,
    /// Which driver drives it, and how.
    pub kind: Kind,
}

impl Model {
    /// Whether the kernel should give it an MSI, if it has one. The
    /// 8254x, on PCI, are left polled: Linux's e1000 never uses their
    /// MSI either, and only INTx is known to work on them.
    pub fn msi(&self) -> bool {
        match self.kind {
            Kind::Em(mac) => mac.pcie(),
            Kind::Igb(_) | Kind::Igc(_) | Kind::Ixgbe(_) | Kind::I40e(_) | Kind::Pch(_) => true,
        }
    }

    /// Over how many [`Lane`]s it can spread what it receives: 1 for a card
    /// that has none, and receives by itself.
    pub fn lanes(&self) -> usize {
        let queues = match self.kind {
            Kind::Em(_) | Kind::Pch(_) => 1,
            Kind::Igb(mac) => mac.lanes(),
            Kind::Igc(_) => igc::LANES,
            Kind::Ixgbe(_) => ixgbe::RECEIVE_QUEUES,
            Kind::I40e(_) => i40e::RECEIVE_QUEUES,
        };
        queues.min(Spread::MOST)
    }
}

/// The families of cards, each with its own driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The e1000 and e1000e family ([`em`]).
    Em(em::Mac),
    /// The igb family ([`igb`]).
    Igb(igb::Mac),
    /// The igc family ([`igc`]).
    Igc(igc::Mac),
    /// The ixgbe family ([`ixgbe`]).
    Ixgbe(ixgbe::Mac),
    /// The i40e family ([`i40e`]).
    I40e(i40e::Mac),
    /// The Ethernet in the chipset ([`pch`]).
    Pch(pch::Mac),
}

/// The card with Intel's device ID `device`, if a driver here knows it.
/// Only copper cards are taken from the gigabit families: their fiber and
/// SerDes ones set their links up differently, which nothing here does
/// yet. The faster cards are taken whatever they are wired to, cages and
/// backplanes too ([`ixgbe`], [`i40e`]).
pub fn identify(vendor: u16, device: u16) -> Option<Model> {
    if vendor != VENDOR {
        return None;
    }
    em::identify(device)
        .map(|(name, mac)| Model { name, kind: Kind::Em(mac) })
        .or_else(|| igb::identify(device).map(|(name, mac)| Model { name, kind: Kind::Igb(mac) }))
        .or_else(|| igc::identify(device).map(|(name, mac)| Model { name, kind: Kind::Igc(mac) }))
        .or_else(|| {
            ixgbe::identify(device).map(|(name, mac)| Model { name, kind: Kind::Ixgbe(mac) })
        })
        .or_else(|| i40e::identify(device).map(|(name, mac)| Model { name, kind: Kind::I40e(mac) }))
        .or_else(|| pch::identify(device).map(|(name, mac)| Model { name, kind: Kind::Pch(mac) }))
}

/// What the kernel gives a card to be set up with.
pub struct Resources<'a> {
    /// Gives zeroed DMA memory, in pages.
    pub alloc: &'a mut dyn FnMut(usize) -> Option<Dma>,
    /// Waits the given number of microseconds.
    pub delay: &'a mut dyn FnMut(u32),
    /// Takes the card's lanes, in their order, if [`Interrupt::Lanes`] asks
    /// for them: false if it has no room for one. Those it has are of no
    /// use if the card then fails.
    pub lanes: &'a mut dyn FnMut(Lane) -> bool,
}

/// Resets the card `model`, whose registers are `regs` (its first BAR),
/// and sets it running, with interrupts as `interrupt` says: no more lanes
/// than it has ([`Model::lanes`]). `fallback_mac` is its address if it has
/// none that can be read. The chips in the chipset are started by
/// [`pch::start`] instead, and the X710's family by [`i40e::start`].
pub fn start(
    model: Model,
    regs: Mmio,
    interrupt: Interrupt,
    fallback_mac: [u8; 6],
    resources: Resources<'_>,
) -> Result<Card, Error> {
    if matches!(interrupt, Interrupt::Lanes(spread) if spread.lanes() > model.lanes()) {
        return Err(Error::Unsupported("so many receive queues"));
    }
    // Each in a frame of its own, as a card is large.
    match model.kind {
        Kind::Em(mac) => {
            let Resources { alloc, delay, .. } = resources;
            em::start(model.name, mac, regs, interrupt, fallback_mac, alloc, delay)
        }
        Kind::Igb(mac) => igb::start(model.name, mac, regs, interrupt, fallback_mac, resources),
        Kind::Igc(_) => igc::start(model.name, regs, interrupt, fallback_mac, resources),
        Kind::Ixgbe(mac) => ixgbe::start(model.name, mac, regs, interrupt, fallback_mac, resources),
        Kind::I40e(_) => Err(Error::Unsupported("an X710 without its jack")),
        Kind::Pch(_) => Err(Error::Unsupported("the chipset's Ethernet without its platform")),
    }
}

/// What tells one family's running card from another's.
struct Ops {
    /// The interrupt cause register, which reading acknowledges.
    icr: usize,
    /// The link, as the card's registers say.
    link: fn(&Mmio) -> Link,
    /// Stops the card: its interrupts off, then its DMA.
    halt: fn(&Mmio),
    /// Has the card drop received frames longer than this, a VLAN tag
    /// counted and the check sequence not: only on cards that have jumbo
    /// frames.
    set_longest: Option<fn(&Mmio, usize)>,
    /// Where LEDCTL is, which says what the port's lights show: `None` on a
    /// card whose lights are told otherwise.
    ledctl: Option<usize>,
    /// Its fastest link, in megabits a second.
    fastest: u32,
    /// How many frames it had no room for since this was last called, with
    /// so many lanes.
    missed: fn(&Mmio, usize) -> u32,
}

/// A card set up and running.
pub struct Card {
    regs: Mmio,
    /// Its receive queue, unless its lanes have several.
    receiver: Option<Receiver>,
    transmitter: Transmitter,
    info: Info,
    interrupt: Interrupt,
    ops: &'static Ops,
    /// What the chips in the chipset keep, which they stop through and
    /// watch their link with.
    pch: Option<pch::Pch>,
    /// Where its family keeps the addresses it takes besides its own: none
    /// on a chip in the chipset, whose management engine shares them.
    filters: Option<&'static shared::Filters>,
    /// What its jack tends, on a 10 gigabit card, as it was at the start.
    tended: ixgbe::Tended,
    /// The link as its jack last saw it, where the registers do not say.
    told: Option<Link>,
    /// The register that unmasks the vector for room to send, on a card
    /// with lanes.
    unmask_room: usize,
    /// What its counters said until now, which start again when they are
    /// read.
    errors: Errors,
    /// Whether it was stopped.
    stopped: bool,
}

impl Card {
    fn new(
        model: &'static str,
        mac: [u8; 6],
        regs: Mmio,
        (receiver, transmitter): (impl Into<Option<Receiver>>, Transmitter),
        interrupt: Interrupt,
        ops: &'static Ops,
    ) -> Card {
        let receiver = receiver.into();
        let receive = match (&receiver, interrupt) {
            (Some(receiver), _) => receiver.count(),
            (None, Interrupt::Lanes(spread)) => spread.lanes() * transmitter.count(),
            (None, _) => 1,
        };
        let info = Info {
            model,
            mac,
            // One receive descriptor is always the card's tail, and one
            // transmit descriptor tells a full ring from an empty one.
            receive_slots: (receive - 1) as u16,
            transmit_slots: (transmitter.count() - 1) as u16,
        };
        Card {
            regs,
            receiver,
            transmitter,
            info,
            interrupt,
            ops,
            pch: None,
            filters: None,
            tended: ixgbe::Tended::default(),
            told: None,
            unmask_room: 0,
            errors: Errors::default(),
            stopped: false,
        }
    }

    /// The card's jack, if anything of it can be told or read.
    pub fn jack(&self) -> Option<Jack> {
        Jack::new(&self.regs, self.ops.ledctl, &self.tended)
    }
}

impl Nic for Card {
    fn info(&self) -> Info {
        self.info
    }

    fn link(&self) -> Link {
        self.told.unwrap_or_else(|| (self.ops.link)(&self.regs))
    }

    fn set_link(&mut self, link: Link) {
        self.told = Some(link);
    }

    fn failed(&self) -> bool {
        // A card that is gone reads as all ones; an 82579's rings stop
        // when its management engine lost a tail.
        self.regs.read32(shared::reg::STATUS) == u32::MAX
            || self.transmitter.broken()
            || self.receiver.as_ref().is_some_and(Receiver::broken)
    }

    fn receive(&mut self, frame: &mut [u8]) -> Option<usize> {
        self.take(frame).map(|taken| taken.len)
    }

    fn take(&mut self, frame: &mut [u8]) -> Option<Taken> {
        let receiver = self.receiver.as_mut().filter(|_| !self.stopped)?;
        if let Some(taken) = receiver.take(frame) {
            return Some(taken);
        }
        if self.interrupt == Interrupt::Msi {
            // Acknowledge the interrupt, then look again for a frame that
            // came in between.
            let _ = self.regs.read32(self.ops.icr);
            if receiver.is_waiting() {
                return receiver.take(frame);
            }
        }
        // With nothing more to take, a chip in the chipset sees to its
        // link.
        if let Some(pch) = &mut self.pch {
            pch.look();
        }
        None
    }

    fn can_send(&mut self) -> bool {
        if self.stopped {
            return false;
        }
        if self.transmitter.can_send() {
            return true;
        }
        if matches!(self.interrupt, Interrupt::Lanes(_)) {
            // The vector for room, which masks itself each time, and is
            // raised at once if there was some already.
            self.regs.write32(self.unmask_room, lanes::ROOM);
        }
        false
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        !self.stopped && self.transmitter.send(frame, None)
    }

    fn longest(&self) -> usize {
        self.ops.set_longest.map_or(MAX_FRAME, |_| self.transmitter.longest())
    }

    fn set_longest(&mut self, bytes: usize) -> Result<(), Error> {
        if bytes > self.longest() {
            return Err(Error::Unsupported("such long frames"));
        }
        if let Some(set) = self.ops.set_longest.filter(|_| !self.stopped) {
            set(&self.regs, bytes);
            self.transmitter.set_longest(bytes);
        }
        Ok(())
    }

    fn offloads(&self) -> Offloads {
        self.transmitter.offloads()
    }

    fn send_with(&mut self, packet: &[u8], work: Work) -> bool {
        !self.stopped && self.transmitter.send(packet, Some(work))
    }

    fn flush(&mut self) {
        if self.stopped {
            return;
        }
        if let Some(receiver) = &mut self.receiver {
            receiver.flush();
        }
        self.transmitter.flush();
    }

    fn dropped(&self) -> u64 {
        self.receiver.as_ref().map_or(0, Receiver::dropped)
    }

    fn errors(&mut self) -> Errors {
        // One that is gone reads as all ones.
        if !self.stopped && !self.failed() {
            let lanes =
                if let Interrupt::Lanes(spread) = self.interrupt { spread.lanes() } else { 1 };
            self.errors.damaged += u64::from(self.regs.read32(shared::reg::CRCERRS));
            self.errors.missed += u64::from((self.ops.missed)(&self.regs, lanes));
        }
        self.errors
    }

    fn fastest(&self) -> u32 {
        self.ops.fastest
    }

    fn set_receive(&mut self, receive: Receive<'_>) -> Result<Filtered, Error> {
        let filters = self.filters.ok_or(Error::Unsupported("extra addresses"))?;
        Ok(shared::set_receive(&self.regs, filters, receive))
    }

    fn stop(&mut self) {
        if !self.stopped {
            self.stopped = true;
            match &self.pch {
                Some(pch) => pch.halt(),
                None => (self.ops.halt)(&self.regs),
            }
        }
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
