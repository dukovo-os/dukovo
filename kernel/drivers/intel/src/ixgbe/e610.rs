// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The E610: the X550's MAC, with a firmware that runs the PHY, the link and
//! the module, and is asked about them over the admin command interface
//! ([`super::aci`]). The driver has it bring the link up, and then asks once
//! a second what the link is and which module is in ([`Watch`]).
//!
//! FreeBSD's driver also chooses what the port advertises, which here stays
//! as the NVM has it; reads the firmware's version and tells it the
//! driver's; and takes the link's changes as events.

use radix_hw::Mmio;
use radix_nic::{Delay, Error, Link, Module};

use super::aci::{self, Command};
use super::module::{CABLE_SPEC, KIND_BYTES, Kind, PART_NUMBER, VENDOR_NAME};
use crate::jack::UNANSWERED;

const RESTART_LINK: u16 = 0x605;
const LINK_STATUS: u16 = 0x607;
const MODULE_MEMORY: u16 = 0x6ee;

/// The restart's flags: restart, with the link enabled.
const RESTART_AND_ENABLE: u32 = (1 << 1) | (1 << 2);
/// The link status's flag that asks for no events, and its answer's bits:
/// the link is up, and a module or cable is there.
const NO_EVENTS: u32 = 0x2;
const UP: u32 = 1 << 0;
const MEDIA: u32 = 1 << 6;
/// The answer's size in bytes and words.
const STATUS_BYTES: u16 = 56;
const STATUS_WORDS: usize = 14;
/// The speeds, a bit each from the lowest.
const SPEEDS: [u32; 6] = [10, 100, 1_000, 2_500, 5_000, 10_000];
/// The module's address, and the most of its memory asked for at once.
const MEMORY: u8 = 0x50;
const BLOCK: usize = 16;

/// What the firmware says of the port.
#[derive(Clone, Copy)]
struct Status {
    mbps: u32,
    media: bool,
}

#[inline(never)]
fn status(regs: &Mmio, delay: &mut Delay<'_>) -> Option<Status> {
    let command = Command { opcode: LINK_STATUS, flags: 0, params: [NO_EVENTS << 16, 0, 0, 0] };
    let mut answer = [0; STATUS_WORDS];
    if !aci::run(regs, command, &mut answer, STATUS_BYTES, delay) {
        return None;
    }
    let info = (answer[0] >> 16) & 0xff;
    let speed = answer[2] >> 16;
    let mbps = SPEEDS.iter().enumerate().find(|(bit, _)| speed & (1 << bit) != 0);
    let mbps = mbps.map_or(0, |(_, &mbps)| mbps);
    Some(Status { mbps: if info & UP != 0 { mbps } else { 0 }, media: info & MEDIA != 0 })
}

/// Reads the module's memory at `device` from `offset` on: false if the
/// firmware cannot.
pub(crate) fn read_memory(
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
        // The address on the wires and the offset, on page 0.
        let params = [u32::from(device) << 16, u32::from(offset), 0, 0];
        let command = Command { opcode: MODULE_MEMORY, flags: aci::FLAG_READ, params };
        let mut words = [0; BLOCK / 4];
        if !aci::run(regs, command, &mut words, block.len() as u16, delay) {
            return Ok(false);
        }
        for (byte, from) in block.iter_mut().zip(words.into_iter().flat_map(u32::to_le_bytes)) {
            *byte = from;
        }
        at += block.len();
    }
    Ok(true)
}

/// A port of an E610, tended.
#[derive(Clone, Copy)]
pub(crate) struct Watch {
    /// Whether it has a cage.
    pub(crate) cage: bool,
    /// Its link, when it was last asked for.
    pub(super) link: Link,
    /// The first bytes of the module last told of.
    module: Option<[u8; KIND_BYTES]>,
    /// What was found and not yet told.
    unsaid: Option<Module>,
    /// How many looks in a row the firmware did not answer.
    unanswered: u8,
}

impl Watch {
    /// Has the firmware bring the port's link up, and looks at it once.
    pub(super) fn start(regs: &Mmio, cage: bool, delay: &mut Delay<'_>) -> Result<Watch, Error> {
        let params = [RESTART_AND_ENABLE << 16, 0, 0, 0];
        let command = Command { opcode: RESTART_LINK, flags: 0, params };
        if !aci::run(regs, command, &mut [], 0, delay) {
            return Err(Error::Device("its firmware does not bring the link up"));
        }
        let mut watch =
            Watch { cage, link: Link::default(), module: None, unsaid: None, unanswered: 0 };
        watch.unsaid = watch.look(regs, delay);
        Ok(watch)
    }

    /// Sees to the port: see [`radix_nic::Jack::tend`].
    pub(crate) fn tend(&mut self, regs: &Mmio, delay: &mut Delay<'_>) -> Option<Module> {
        let found = self.look(regs, delay);
        self.unsaid.take().or(found)
    }

    /// Asks for the link and the module, and names a module that is new.
    fn look(&mut self, regs: &Mmio, delay: &mut Delay<'_>) -> Option<Module> {
        // With no answer the link stays as last seen, for a while.
        let Some(status) = status(regs, delay) else {
            self.unanswered = self.unanswered.saturating_add(1);
            if self.unanswered >= UNANSWERED {
                self.link = Link::default();
            }
            return None;
        };
        self.unanswered = 0;
        let mbps = status.mbps;
        self.link = Link { up: mbps > 0, mbps, full_duplex: mbps > 0 };
        if !self.cage {
            return None;
        }
        if !status.media {
            self.module = None;
            return None;
        }
        let mut id = [0; KIND_BYTES];
        if !matches!(read_memory(regs, MEMORY, 0, &mut id, delay), Ok(true))
            || matches!(id[0], 0 | 0xff)
            || self.module == Some(id)
        {
            return None;
        }
        let mut spec = [0];
        let _ = read_memory(regs, MEMORY, CABLE_SPEC, &mut spec, delay);
        let kind = Kind::of(&id, spec[0]).name;
        let mut said = Module { kind, vendor: [b' '; 16], part: [b' '; 16], trouble: None };
        // One whose names cannot be read is named without them.
        let _ = read_memory(regs, MEMORY, VENDOR_NAME, &mut said.vendor, delay);
        let _ = read_memory(regs, MEMORY, PART_NUMBER, &mut said.part, delay);
        self.module = Some(id);
        Some(said)
    }
}
