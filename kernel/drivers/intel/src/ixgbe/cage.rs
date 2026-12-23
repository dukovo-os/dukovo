// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An SFP+ cage and the module in it: its memory over the two wires, and
//! what is done for one that is found, at the start or later, which the
//! board says ([`Board`]).
//!
//! The kernel tends a cage about once a second. A link that is up needs
//! nothing and no look; while it is down the module is asked what it is,
//! and one that is new is set up. A module of both speeds cannot negotiate
//! them, so they are tried in turn when the signal on the fiber changes,
//! and every few seconds in case the card has no pin that says so.

use radix_hw::Mmio;
use radix_nic::{Delay, Error, Module, wait_for};

use super::cs4227;
use super::iosf::Kr;
use super::link;
use super::mdio::Mdio;
use super::module::{CABLE_SPEC, KIND_BYTES, Kind, PART_NUMBER, VENDOR_NAME};
use super::sfp::{self, Speed};
use super::wires::Wires;

/// The module's address on the two wires.
const MEMORY: u8 = 0x50;
/// The most bytes read in one hold of the semaphore, and how often a block
/// is tried.
const BLOCK: usize = 16;
const TRIES: usize = 3;
/// How many looks at a link that stays down before the speeds are tried
/// again.
const PATIENCE: u32 = 10;
/// The module's second address, and its two bytes whose bit 3 selects the
/// rate of each direction (SFF-8472).
const DIAGNOSTICS: u8 = 0x51;
const RATE_SELECTS: [u8; 2] = [0x6e, 0x76];
const RATE_TEN: u8 = 1 << 3;
/// How long a link is waited for at each speed.
const LINK_STEP_US: u32 = 10_000;
const TEN_LINK_US: u32 = 1_000_000;
const ONE_LINK_US: u32 = 500_000;

/// A module's first bytes, and what they say.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Inserted {
    id: [u8; KIND_BYTES],
    kind: Kind,
}

/// What is between a port and its cage, and so what a module needs.
#[derive(Clone, Copy)]
pub(super) enum Board {
    /// The 82599's own analog part, with AUTOC as the NVM has it, and its
    /// pins for the laser.
    I82599 { autoc: u32 },
    /// An X552's CS4227, on the module's wires.
    Retimer(Kr),
    /// An X553 whose internal PHY drives the cage.
    Sfi(Kr),
    /// An X553 with a CS4227 or CS4223 on MDIO, `second` on the second pair
    /// of ports of the four-port one.
    MdioRetimer { kr: Kr, phy: Mdio, second: bool },
}

/// The cage of one port.
#[derive(Clone, Copy)]
pub(crate) struct Cage {
    /// Which port of the card.
    port: usize,
    wires: Wires,
    board: Board,
    module: Option<Inserted>,
    /// What was found and not yet told.
    unsaid: Option<Module>,
    /// Whether the speeds are still to be tried for this module.
    untried: bool,
    /// The signal-lost pin when last looked at.
    signal: u32,
    /// Looks since the speeds were tried.
    looks: u32,
}

impl Cage {
    /// The cage of the port the card's registers are of, after its reset,
    /// with the module in it set up.
    pub(super) fn new(
        regs: &Mmio,
        port: usize,
        wires: Wires,
        board: Board,
        delay: &mut Delay<'_>,
    ) -> Cage {
        let mut cage = Cage {
            port,
            wires,
            board,
            module: None,
            unsaid: None,
            untried: false,
            signal: 0,
            looks: 0,
        };
        cage.signal = cage.signal_now(regs);
        if matches!(board, Board::I82599 { .. }) {
            sfp::laser_on(regs);
        }
        if let Some(module) = cage.identify(regs, delay) {
            cage.insert(regs, module, delay);
        }
        cage
    }

    /// Whether a module was set up.
    pub(super) fn is_full(&self) -> bool {
        self.module.is_some()
    }

    /// Reads the memory at `device` from `offset` on into `out`: false if
    /// nothing answers.
    pub(crate) fn read(
        &self,
        regs: &Mmio,
        device: u8,
        offset: u8,
        out: &mut [u8],
        delay: &mut Delay<'_>,
    ) -> Result<bool, Error> {
        let mut at = usize::from(offset);
        for block in out.chunks_mut(BLOCK) {
            let Ok(offset) = u8::try_from(at) else {
                return Err(Error::Unsupported("reading past a module's memory"));
            };
            let mut answered = false;
            for _ in 0..TRIES {
                let read = self.wires.hold(regs, delay, |bus| bus.read(device, offset, block));
                let Some(read) = read else {
                    return Err(Error::Timeout("waiting for the module's semaphore"));
                };
                answered = read.is_ok();
                if answered {
                    break;
                }
            }
            if !answered {
                return Ok(false);
            }
            at += block.len();
        }
        Ok(true)
    }

    /// Sees to the cage: see [`radix_nic::Jack::tend`].
    pub(crate) fn tend(&mut self, regs: &Mmio, delay: &mut Delay<'_>) -> Option<Module> {
        if self.unsaid.is_some() {
            return self.unsaid.take();
        }
        let signal = self.signal_now(regs);
        if link(regs).up {
            (self.untried, self.signal, self.looks) = (false, signal, 0);
            return None;
        }
        let Some(found) = self.identify(regs, delay) else {
            self.module = None;
            return None;
        };
        if self.module != Some(found) {
            self.insert(regs, found, delay);
            return self.unsaid.take();
        }
        self.looks += 1;
        let due = self.untried || signal != self.signal || self.looks >= PATIENCE;
        if due && found.kind.ten_gigabit && found.kind.one_gigabit {
            self.try_speeds(regs, found.kind.passive, delay);
            (self.untried, self.signal, self.looks) = (false, self.signal_now(regs), 0);
        }
        None
    }

    /// The pin that changes when a signal appears or goes, where the board
    /// has one.
    fn signal_now(&self, regs: &Mmio) -> u32 {
        match self.board {
            Board::I82599 { .. } => sfp::signal(regs),
            _ => 0,
        }
    }

    /// Tries 10 Gb/s and then 1, leaving the one that brought the link up,
    /// or 10 if neither did.
    fn try_speeds(&self, regs: &Mmio, passive: bool, delay: &mut Delay<'_>) {
        for (speed, patience) in [(Speed::Ten, TEN_LINK_US), (Speed::One, ONE_LINK_US)] {
            // One that cannot be set does not bring the link up, and the
            // next is tried.
            let _ = self.run_at(regs, speed, passive, delay);
            if wait_for(delay, patience, LINK_STEP_US, || link(regs).up) {
                return;
            }
        }
        let _ = self.run_at(regs, Speed::Ten, passive, delay);
    }

    /// Has the port and the module run at `speed`.
    fn run_at(
        &self,
        regs: &Mmio,
        speed: Speed,
        passive: bool,
        delay: &mut Delay<'_>,
    ) -> Result<(), &'static str> {
        const UNREACHED: &str = "the card's PHY could not be reached";
        const SILENT: &str = "the board's retimer does not answer";
        let ten = speed == Speed::Ten;
        match self.board {
            Board::I82599 { autoc } => sfp::run_at(regs, autoc, speed, delay),
            Board::Retimer(kr) => {
                self.select_rate(regs, ten, delay);
                kr.negotiate(regs, ten, !ten, delay).map_err(|_| UNREACHED)?;
                if !cs4227::set_line(regs, self.wires, self.port, passive, delay) {
                    return Err(SILENT);
                }
            }
            Board::Sfi(kr) => {
                self.select_rate(regs, ten, delay);
                kr.sfi(regs, ten, passive, delay).map_err(|_| UNREACHED)?;
            }
            Board::MdioRetimer { kr, phy, second } => {
                self.select_rate(regs, ten, delay);
                kr.negotiate(regs, ten, !ten, delay).map_err(|_| UNREACHED)?;
                if !cs4227::set_line_mdio(regs, phy, second, passive, delay) {
                    return Err(SILENT);
                }
            }
        }
        Ok(())
    }

    /// Tells a module of two rates which one is run, for those with no pin
    /// wired for it. One without the address does not answer, which is fine.
    fn select_rate(&self, regs: &Mmio, ten: bool, delay: &mut Delay<'_>) {
        for offset in RATE_SELECTS {
            let _ = self.wires.hold(regs, delay, |bus| {
                let mut value = [0];
                bus.read(DIAGNOSTICS, offset, &mut value)?;
                let value = if ten { value[0] | RATE_TEN } else { value[0] & !RATE_TEN };
                bus.transfer(&[DIAGNOSTICS << 1, offset, value], 0, &mut [])
            });
        }
    }

    /// The module in the cage, if one answers that has its memory ready.
    fn identify(&self, regs: &Mmio, delay: &mut Delay<'_>) -> Option<Inserted> {
        let mut id = [0; KIND_BYTES];
        if !matches!(self.read(regs, MEMORY, 0, &mut id, delay), Ok(true)) {
            return None;
        }
        // A module that answers before its memory is loaded.
        if matches!(id[0], 0 | 0xff) {
            return None;
        }
        let mut spec = [0];
        if !matches!(self.read(regs, MEMORY, CABLE_SPEC, &mut spec, delay), Ok(true)) {
            return None;
        }
        Some(Inserted { id, kind: Kind::of(&id, spec[0]) })
    }

    /// Sets the card up for a module just found.
    fn insert(&mut self, regs: &Mmio, found: Inserted, delay: &mut Delay<'_>) {
        let kind = found.kind;
        let speed = if kind.ten_gigabit { Speed::Ten } else { Speed::One };
        let trouble = match self.board {
            Board::I82599 { autoc } => {
                sfp::set_up(regs, autoc, self.port, kind.passive, speed, delay).err()
            }
            _ => {
                let set = self.run_at(regs, speed, kind.passive, delay).err();
                set.or((!kind.x550em_drives()).then_some("the controller cannot drive this kind"))
            }
        };
        let mut said = Module { kind: kind.name, vendor: [b' '; 16], part: [b' '; 16], trouble };
        // One whose names cannot be read is named without them.
        let _ = self.read(regs, MEMORY, VENDOR_NAME, &mut said.vendor, delay);
        let _ = self.read(regs, MEMORY, PART_NUMBER, &mut said.part, delay);
        self.unsaid = Some(said);
        self.module = Some(found);
        (self.untried, self.looks) = (true, 0);
    }
}
