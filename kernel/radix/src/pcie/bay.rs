// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The light at the bay of a PCIe disk that shows where it is (ADR 0673):
//! Native PCIe Enclosure Management's (NPEM; PCIe 6.0, 6.28), of the port
//! above the disk or of the disk itself, or the attention light of the
//! slot the disk is in.

use radix_hw::pci::Address;
use radix_hw::pcie::slot::{Light, enclosure};
use radix_sync::Mutex;

use super::hotplug::{Slot, slot_above};
use super::port::wait;
use super::{EntryRef, entries, entry};

/// How long a light may take to change, in nanoseconds (6.28).
const CHANGE_NS: u64 = 1_000_000_000;

/// Held while the lights change: a change reads what they show first.
static CHANGE: Mutex<()> = Mutex::new(());

/// A bay's light.
pub enum BayLight {
    /// NPEM's, of the function `entry` whose capability is at `at`.
    Enclosure { entry: PortOrDisk, at: usize },
    /// The slot's attention light.
    Slot(Slot),
}

/// The function that has a bay's light.
pub struct PortOrDisk(EntryRef);

/// The light at the bay of the disk whose controller is at `address`, if
/// it has one.
pub fn light_of(address: Address) -> Option<BayLight> {
    let above = entries(|other| {
        other.address().segment == address.segment
            && other.port.is_downstream()
            && other.below.is_some_and(|(first, _)| first == address.bus)
    });
    for entry in above.into_iter().chain(entry(address)) {
        let function = &entry.function;
        let at = function.find_extended_capability(enclosure::ID);
        if let Some(at) =
            at.filter(|at| enclosure::locates(function.read32(at + enclosure::CAPABILITY)))
        {
            return Some(BayLight::Enclosure { entry: PortOrDisk(entry), at });
        }
    }
    let slot = slot_above(address)?;
    slot.attention().is_some().then_some(BayLight::Slot(slot))
}

impl BayLight {
    /// Whose light it is, in a word.
    pub fn kind(&self) -> &'static str {
        match self {
            BayLight::Enclosure { .. } => "npem",
            BayLight::Slot(_) => "slot",
        }
    }

    /// Whether it shows where the bay is.
    pub fn is_lit(&self) -> bool {
        match self {
            BayLight::Enclosure { entry, at } => {
                let control = entry.0.function.read32(at + enclosure::CONTROL);
                control != u32::MAX && control & enclosure::LOCATE != 0
            }
            BayLight::Slot(slot) => slot.attention() == Some(Light::Blinking),
        }
    }

    /// Has it show where the bay is, or no longer. False if it does not.
    pub fn set(&self, on: bool) -> bool {
        let _one = CHANGE.lock();
        match self {
            BayLight::Enclosure { entry, at } => {
                let function = &entry.0.function;
                let control = function.read32(at + enclosure::CONTROL);
                if control == u32::MAX {
                    return false;
                }
                let status = at + enclosure::STATUS;
                // The change before has completed: its bit is cleared, and
                // set again by this one.
                function.write32(status, enclosure::COMMAND_COMPLETED);
                function.write32(at + enclosure::CONTROL, enclosure::show(control, on));
                wait(|| function.read32(status) & enclosure::COMMAND_COMPLETED == 0, CHANGE_NS)
            }
            BayLight::Slot(slot) => {
                slot.set_attention(if on { Light::Blinking } else { Light::Off })
            }
        }
    }
}
