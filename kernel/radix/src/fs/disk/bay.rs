// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bays of the disks that may come and go while the machine runs, and
//! the lights that show where one is (ADR 0673): an NVMe disk's, a slot
//! with a light of its own or the port's above it ([`crate::pcie`]), and a
//! SATA disk's, a port of an AHCI controller with a light for each
//! ([`super::ahci`]).
//!
//! A disk behind a RAID controller has its bay there
//! ([`super::megaraid`]), and any other disk has none.

use core::fmt::{self, Write};

use radix_hw::pci::Address;

use super::{Kept, Name, ahci, nvme};
use crate::pcie::{self, Refusal};

/// Where a disk is, and what holds it there.
pub struct Bay {
    disk: Name,
    place: Place,
}

/// The two kinds of bay.
enum Place {
    /// An NVMe disk's: where its controller is.
    Pcie(Address),
    /// A SATA disk's: its controller, and the port there.
    Sata(Address, usize),
}

/// The bay of the disk `name`, if it has one.
pub fn of(name: &str) -> Option<Bay> {
    let pcie = || nvme::address_of(name).map(Place::Pcie);
    let sata = || ahci::place(name).map(|(source, port)| Place::Sata(source, port));
    let place = pcie().or_else(sata)?;
    let mut disk = Name::new();
    disk.push_str(name);
    Some(Bay { disk, place })
}

impl Bay {
    /// Whether its light is on, and whose it is; `None` without one.
    fn light(&self) -> Option<(&'static str, bool)> {
        match self.place {
            Place::Pcie(address) => {
                pcie::light_of(address).map(|light| (light.kind(), light.is_lit()))
            }
            Place::Sata(..) => ahci::is_lit(self.disk.as_str()).map(|lit| ("ahci", lit)),
        }
    }

    /// Whether it has a light that shows where it is.
    pub fn has_light(&self) -> bool {
        self.light().is_some()
    }

    /// Whether that light is on.
    pub fn is_lit(&self) -> bool {
        self.light().is_some_and(|(_, lit)| lit)
    }

    /// Turns the light on or off; false when it does not change.
    pub fn set_light(&self, on: bool) -> bool {
        match self.place {
            Place::Pcie(address) => pcie::light_of(address).is_some_and(|light| light.set(on)),
            Place::Sata(..) => ahci::light(self.disk.as_str(), on),
        }
    }

    /// Whether the disk can be taken out while the machine runs.
    pub fn is_removable(&self) -> bool {
        match self.place {
            Place::Pcie(address) => pcie::slot_above(address).is_some(),
            Place::Sata(..) => true,
        }
    }

    /// Has the disk let go of, so that it can be taken out, with the other
    /// disks on the same card, and waits until it is.
    ///
    /// # Errors
    ///
    /// Why it was not; nothing has changed then.
    pub fn take_out(&self) -> Result<(), Refusal> {
        match self.place {
            Place::Pcie(address) => {
                let none = Refusal::Kept(Kept::Driver(nvme::DRIVER));
                pcie::slot_above(address).ok_or(none)?.set_power(false)
            }
            Place::Sata(..) => ahci::let_go(self.disk.as_str()).map_err(Refusal::Kept),
        }
    }

    /// Writes the disk's `bay` file, a word and its value a line.
    pub fn write(&self, text: &mut dyn Write) -> fmt::Result {
        match self.place {
            Place::Pcie(address) => {
                if let Some(slot) = pcie::slot_above(address) {
                    writeln!(text, "slot {slot}")?;
                }
                writeln!(text, "controller {address}")?;
            }
            Place::Sata(source, port) => {
                writeln!(text, "port {port}")?;
                writeln!(text, "controller {source}")?;
            }
        }
        let (kind, lit) = self.light().unwrap_or(("none", false));
        writeln!(text, "light {kind}")?;
        writeln!(text, "locate {}", u8::from(lit))?;
        writeln!(text, "removable {}", u8::from(self.is_removable()))
    }
}

/// Looks again for disks: starts every card in a slot, and every disk on a
/// SATA port, that is there and not in use.
pub fn rescan() {
    pcie::rescan();
    ahci::rescan();
}
