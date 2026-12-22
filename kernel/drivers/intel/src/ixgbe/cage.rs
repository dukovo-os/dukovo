// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An SFP+ cage and the module in it: its memory over the two wires, and
//! what is done for one that is found, at the start or later.
//!
//! The kernel tends a cage about once a second. A link that is up needs
//! nothing and no look; while it is down the module is asked what it is,
//! and one that is new is set up. A module of both speeds cannot negotiate
//! them, so they are tried in turn when the signal on the fiber changes,
//! and every few seconds in case the card has no pin that says so.

use radix_hw::Mmio;
use radix_nic::{Delay, Error, Module};

use super::i2c::{Bus, I2CCTL_82599};
use super::module::{CABLE_SPEC, KIND_BYTES, Kind, PART_NUMBER, VENDOR_NAME};
use super::sfp::{self, Speed};
use super::sync::{give_semaphore, take_semaphore};
use super::{PHY_SEMAPHORES, link};

/// The module's address on the two wires.
const MEMORY: u8 = 0x50;
/// The most bytes read in one hold of the semaphore, and how often a block
/// is tried.
const BLOCK: usize = 16;
const TRIES: usize = 3;
/// How many looks at a link that stays down before the speeds are tried
/// again.
const PATIENCE: u32 = 10;

/// A module's first bytes, and what they say.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Inserted {
    id: [u8; KIND_BYTES],
    kind: Kind,
}

/// The cage of one port of an 82599.
#[derive(Clone, Copy)]
pub(crate) struct Cage {
    /// Which port of the card.
    port: usize,
    /// AUTOC as the NVM has it.
    autoc: u32,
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
    pub(super) fn new(regs: &Mmio, port: usize, delay: &mut Delay<'_>) -> Cage {
        let mut cage = Cage {
            port,
            autoc: sfp::autoc(regs),
            module: None,
            unsaid: None,
            untried: false,
            signal: sfp::signal(regs),
            looks: 0,
        };
        sfp::laser_on(regs);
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
        let semaphore = PHY_SEMAPHORES[self.port];
        let mut at = usize::from(offset);
        for block in out.chunks_mut(BLOCK) {
            let Ok(offset) = u8::try_from(at) else {
                return Err(Error::Unsupported("reading past a module's memory"));
            };
            let mut answered = false;
            for _ in 0..TRIES {
                if !take_semaphore(regs, semaphore, delay) {
                    return Err(Error::Timeout("waiting for the module's semaphore"));
                }
                answered = Bus::new(regs, &I2CCTL_82599, delay).read(device, offset, block).is_ok();
                give_semaphore(regs, semaphore, delay);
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
        let signal = sfp::signal(regs);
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
            sfp::try_speeds(regs, self.autoc, delay);
            (self.untried, self.signal, self.looks) = (false, sfp::signal(regs), 0);
        }
        None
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
        let trouble = sfp::set_up(regs, self.autoc, self.port, kind.passive, speed, delay).err();
        let mut said = Module { kind: kind.name, vendor: [b' '; 16], part: [b' '; 16], trouble };
        // One whose names cannot be read is named without them.
        let _ = self.read(regs, MEMORY, VENDOR_NAME, &mut said.vendor, delay);
        let _ = self.read(regs, MEMORY, PART_NUMBER, &mut said.part, delay);
        self.unsaid = Some(said);
        self.module = Some(found);
        (self.untried, self.looks) = (true, 0);
    }
}
