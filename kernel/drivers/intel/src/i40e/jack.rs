// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of an X710's port its firmware is asked for, by one that may wait:
//! the link, the module in its cage, and which frames it takes. And its
//! light, which is a pin of the card's.

use radix_hw::Mmio;
use radix_nic::{Delay, Error, Filtered, Light, Link, Module, Receive};

use super::firmware::{Capabilities, Firmware, Place, Port, Vsi};
use super::{Chip, Mac, Socket, reg};
use crate::ixgbe::module::{self, KIND_BYTES, Kind};
use crate::jack::UNANSWERED;

/// The address of a module's first memory on its wires.
const ABOUT: u8 = 0x50;
/// Where a QSFP module has its maker's name and part number; an SFP one's
/// are in [`module`].
const QUAD_VENDOR_NAME: u8 = 148;
const QUAD_PART_NUMBER: u8 = 168;

/// The most addresses taken besides the card's own: with more it takes every
/// frame.
const EXTRAS: usize = 64;

/// How much was made of the module in the cage. One is looked at when it was
/// there a second ago too: the firmware takes a while to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Nothing,
    Something,
    All,
}

/// The jack of a card.
pub struct Jack {
    regs: Mmio,
    firmware: Firmware,
    seid: u16,
    mac: Mac,
    /// Its light's register, and what that held when the card was set up.
    light: Option<(usize, u32)>,
    seen: Seen,
    /// The page that a QSFP module's upper half is to have.
    page: u8,
    /// The addresses it takes besides the card's own, and how many.
    extras: ([[u8; 6]; EXTRAS], usize),
    /// Whether it takes every frame.
    takes_all: bool,
    /// How many looks at the port in a row its firmware did not answer.
    unanswered: u8,
}

impl Jack {
    pub(super) fn new(
        regs: &Mmio,
        firmware: Firmware,
        vsi: Vsi,
        mac: Mac,
        has: &Capabilities,
        port: usize,
    ) -> Jack {
        Jack {
            regs: regs.clone(),
            firmware,
            seid: vsi.seid,
            mac,
            light: light(regs, mac, has, port),
            seen: Seen::Nothing,
            page: 0,
            extras: ([[0; 6]; EXTRAS], 0),
            takes_all: false,
            unanswered: 0,
        }
    }

    /// Where the byte at `offset` of a module's memory is, at the address
    /// `device`: a QSFP one has a single address.
    fn place(&self, device: u8) -> Option<Place> {
        match self.mac.socket {
            Socket::Sfp => Some(Place::Address(device)),
            Socket::Qsfp => (device == ABOUT).then_some(Place::Page(self.page)),
            Socket::Copper | Socket::Board => None,
        }
    }

    /// Reads the module's memory from `offset` on into `out`: whether it
    /// answered.
    fn read_bytes(
        &mut self,
        place: Place,
        offset: u8,
        out: &mut [u8],
        delay: &mut Delay<'_>,
    ) -> Result<bool, Error> {
        for (byte, offset) in out.iter_mut().zip(offset..=u8::MAX) {
            let read = self.firmware.module_byte(place, offset, delay);
            let Some(value) = read.map_err(|why| why.of("reading its module"))? else {
                return Ok(false);
            };
            *byte = value;
        }
        Ok(true)
    }

    /// What the module in the cage is, for the log, whose port is `port`.
    fn module(&mut self, port: &Port, delay: &mut Delay<'_>) -> Module {
        let is_quad = self.mac.socket == Socket::Qsfp;
        let (vendor_at, part_at) = if is_quad {
            (QUAD_VENDOR_NAME, QUAD_PART_NUMBER)
        } else {
            (module::VENDOR_NAME, module::PART_NUMBER)
        };
        let place = if is_quad { Place::Page(0) } else { Place::Address(ABOUT) };
        // What cannot be read stays empty, which the log says.
        let (mut vendor, mut part, mut id, mut spec) = ([0; 16], [0; 16], [0; KIND_BYTES], [0]);
        let mut read = |at: u8, out: &mut [u8]| {
            self.firmware.reads_modules() && self.read_bytes(place, at, out, delay) == Ok(true)
        };
        let _ = read(vendor_at, &mut vendor) && read(part_at, &mut part);
        let kind = name(port.kind).unwrap_or_else(|| {
            if !is_quad && read(0, &mut id) && read(module::CABLE_SPEC, &mut spec) {
                Kind::of(&id, spec[0]).name
            } else {
                "unnamed kind of"
            }
        });
        let is_refused = !port.qualified && !port.link.up;
        let trouble = is_refused.then_some("the card's NVM does not let it be used");
        Module { kind, vendor, part, trouble }
    }

    /// Has the card take the frames for `wanted` and for no other address but
    /// its own: false if it has no room for them all.
    fn set_extras(&mut self, wanted: &[[u8; 6]], delay: &mut Delay<'_>) -> bool {
        let (extras, count) = &mut self.extras;
        // From the last, whose place the one after it would take.
        for index in (0..*count).rev() {
            if !wanted.contains(&extras[index]) {
                let _ = self.firmware.remove_address(self.seid, extras[index], delay);
                *count -= 1;
                extras.swap(index, *count);
            }
        }
        for &address in wanted {
            if extras[..*count].contains(&address) {
                continue;
            }
            if *count == EXTRAS || self.firmware.add_address(self.seid, address, delay).is_err() {
                return false;
            }
            extras[*count] = address;
            *count += 1;
        }
        true
    }

    fn take_all(&mut self, all: bool, delay: &mut Delay<'_>) -> Result<(), Error> {
        if self.takes_all != all {
            let told = self.firmware.take_all(self.seid, all, delay);
            told.map_err(|why| why.of("setting which frames it takes"))?;
            self.takes_all = all;
        }
        Ok(())
    }
}

impl radix_nic::Jack for Jack {
    fn light(&mut self, light: Light) -> Result<(), Error> {
        let (at, usual) = self.light.ok_or(Error::Unsupported("its lights"))?;
        let mut steady = usual & !(reg::PIN_SHOWS | reg::PIN_BLINKS);
        if self.mac.chip == Chip::X710Tl {
            // Its PHY drives the pin until it is made the card's light.
            steady = (steady & !reg::PIN_FUNCTION) | reg::PIN_LIGHT;
        }
        let value = match light {
            Light::On => steady | reg::PIN_ON,
            Light::Off => steady,
            Light::Usual => usual,
        };
        self.regs.write32(at, value);
        Ok(())
    }

    fn is_cage(&self) -> bool {
        matches!(self.mac.socket, Socket::Sfp | Socket::Qsfp)
    }

    fn read(
        &mut self,
        device: u8,
        offset: u8,
        out: &mut [u8],
        delay: &mut Delay<'_>,
    ) -> Result<bool, Error> {
        if !self.is_cage() {
            return Err(Error::Unsupported("modules"));
        }
        if !self.firmware.reads_modules() {
            return Err(Error::Unsupported("reading modules with firmware this old"));
        }
        let port = self.firmware.port(delay).map_err(|why| why.of("looking for a module"))?;
        match self.place(device).filter(|_| port.present) {
            Some(place) => self.read_bytes(place, offset, out, delay),
            None => Ok(false),
        }
    }

    fn turn(&mut self, page: u8, _: &mut Delay<'_>) -> Result<(), Error> {
        // The firmware is told with each byte.
        self.page = page;
        Ok(())
    }

    fn tends(&self) -> bool {
        true
    }

    fn has_news(&self) -> bool {
        self.firmware.admin.has_event()
    }

    fn tend(&mut self, delay: &mut Delay<'_>) -> (Option<Link>, Option<Module>) {
        self.firmware.admin.drain_events();
        let Ok(port) = self.firmware.port(delay) else {
            self.unanswered = self.unanswered.saturating_add(1);
            return ((self.unanswered >= UNANSWERED).then(Link::default), None);
        };
        self.unanswered = 0;
        let mut found = None;
        self.seen = match (port.present && self.is_cage(), self.seen) {
            (false, _) => Seen::Nothing,
            (true, Seen::Nothing) => Seen::Something,
            (true, Seen::Something) => {
                found = Some(self.module(&port, delay));
                Seen::All
            }
            (true, Seen::All) => Seen::All,
        };
        (Some(port.link), found)
    }

    fn set_receive(
        &mut self,
        receive: Receive<'_>,
        delay: &mut Delay<'_>,
    ) -> Result<Filtered, Error> {
        let (wanted, all): (&[[u8; 6]], bool) = match receive {
            Receive::Own => (&[], false),
            Receive::Extra(addresses) => (addresses, false),
            // The addresses it has filters for stay: it is to take them
            // again after this.
            Receive::All => return self.take_all(true, delay).map(|()| Filtered::Exact),
        };
        let fits = self.set_extras(wanted, delay);
        self.take_all(all || !fits, delay)?;
        Ok(if fits { Filtered::Exact } else { Filtered::Promiscuous })
    }
}

/// The register of the first light that the port `port` has, and what is in
/// it.
fn light(regs: &Mmio, mac: Mac, has: &Capabilities, port: usize) -> Option<(usize, u32)> {
    if mac.phy_has_lights {
        return None;
    }
    reg::LIGHTS
        // The X710-TL does not say which are lights: all of these are.
        .filter(|pin| mac.chip == Chip::X710Tl || has.lights & (1 << pin) != 0)
        .map(|pin| reg::GLGEN_GPIO_CTL + 4 * pin)
        .map(|at| (at, regs.read32(at)))
        .find(|(_, pin)| pin & reg::PIN_ANY_PORT == 0 && (pin & reg::PIN_PORT) as usize == port)
}

/// What a kind of wire (`I40E_PHY_TYPE`) that a module has is called.
fn name(kind: u8) -> Option<&'static str> {
    Some(match kind {
        0x0a | 0x18 => "40GBASE-CR4",
        0x0b | 0x16 | 0x17 => "passive direct-attach cable",
        0x0c => "10 Gb/s active optical cable",
        0x0d => "40 Gb/s active optical cable",
        0x14 => "10GBASE-SR",
        0x15 => "10GBASE-LR",
        0x19 => "40GBASE-SR4",
        0x1a => "40GBASE-LR4",
        0x1b => "1000BASE-SX",
        0x1c => "1000BASE-LX",
        0x1d => "1000BASE-T",
        0x20 => "25GBASE-CR",
        0x21 => "25GBASE-SR",
        0x22 => "25GBASE-LR",
        0x23 => "25 Gb/s active optical cable",
        0x24 => "25 Gb/s active copper cable",
        _ => return None,
    })
}
