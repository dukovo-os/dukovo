// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The power states of the PCI Express links (Phase 22b, ADR 1184): what
//! the kernel setting `pci.link_power` chooses.
//!
//! A link with nothing to carry can rest in L0s or L1 (Active State Power
//! Management), and its two ends go there and back without software. All
//! that is chosen is which of the states each end may use. The firmware
//! sets that at power-on, and many firmwares leave a link awake that could
//! rest, which on a laptop costs a watt or more: with one link awake, the
//! processor's own deepest idle states stay out of reach.
//!
//! [`Power::Save`] adds L1 to what the firmware chose, wherever both ends
//! have it and every endpoint below can wait the time that the way up takes
//! to wake. It never adds L0s, which saves little and has more faulty
//! implementations than any other part of PCI Express.
//! [`Power::Performance`] keeps every link awake, and [`Power::Firmware`]
//! puts back what the firmware chose. L1's substates and the links' clocks
//! stay as the firmware set them.
//!
//! The kernel leaves all links alone where the firmware wants that: when
//! the FADT says so, or the host bridge keeps its PCI Express capabilities
//! ([`super::osc`]). It leaves one alone whose driver sets it for its own
//! chip ([`DRIVERS_OWN`]).
//!
//! A card that comes while the machine runs has nothing the firmware chose
//! for it: its link starts awake at both ends, and then does as the setting
//! says ([`settle`]).

use core::sync::atomic::Ordering;

use radix_hal::Aml;
use radix_hw::pcie::{PortType, aspm, express};
use radix_klog::info;
use radix_sync::SpinLock;

use super::{Entry, EntryRef, entries, osc};
use crate::Arch;

/// What the links may do while they carry nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// What the firmware chose for each.
    Firmware,
    /// Stay awake.
    Performance,
    /// Rest in L1.
    Save,
}

impl Power {
    /// The setting's word for it.
    pub fn name(self) -> &'static str {
        match self {
            Power::Firmware => "firmware",
            Power::Performance => "performance",
            Power::Save => "save",
        }
    }

    /// The choice named `name`.
    pub fn parse(name: &str) -> Option<Power> {
        [Power::Firmware, Power::Performance, Power::Save]
            .into_iter()
            .find(|power| power.name() == name)
    }
}

/// The network chips, by vendor and device ID, whose links the kernel
/// leaves as the firmware and their drivers set them. Realtek's and
/// Atheros's drivers set the chip's own side of the power states with the
/// link's, and Intel's 82573, 82574 and 82583 stop receiving in L1.
const DRIVERS_OWN: [(u16, &[u16]); 3] = [
    (0x10ec, &[0x8125, 0x8126, 0x8127, 0x8136, 0x8161, 0x8162, 0x8168, 0x8169]),
    (0x1969, &[]),
    (0x8086, &[0x108b, 0x108c, 0x109a, 0x10d3, 0x10f6, 0x150c]),
];

/// What the links have been set to.
static POWER: SpinLock<Power> = SpinLock::new(Power::Firmware);

/// What the links have been set to.
pub fn power() -> Power {
    *POWER.lock()
}

/// Sets every link to `power`; false when the firmware keeps the links to
/// itself, and there is nothing but what it chose.
pub fn set_power(power: Power) -> bool {
    let entries = entries(|_| true);
    let ours = !<Arch as Aml>::keeps_pcie_links()
        && entries.iter().any(|entry| entry.control & osc::CAPABILITY != 0);
    if !ours {
        return power == Power::Firmware;
    }
    // Held to the end, so that of two at once the last one wins on every
    // link.
    let mut now = POWER.lock();
    if *now == power {
        return true;
    }
    let mut resting = 0;
    let mut links = 0;
    for port in entries.iter().filter(|entry| is_ours(&entries, entry)) {
        let rests = set_link(&entries, port, power);
        links += 1;
        resting += usize::from(rests);
    }
    *now = power;
    drop(now);
    info!("PCIe: {resting} of {links} links may rest in L1");
    true
}

/// Sets `port`'s link as the others are set: a card came into its slot, or
/// the link was reset, which its lower end forgets its states with.
pub(super) fn settle(port: &Entry) {
    if <Arch as Aml>::keeps_pcie_links() {
        return;
    }
    let entries = entries(|_| true);
    // A change of the setting that did not see the card ends first.
    let power = POWER.lock();
    if is_ours(&entries, port) {
        set_link(&entries, port, *power);
    }
}

/// Keeps `port`'s end of its link awake before another card comes: what the
/// firmware chose was for the card that was there at power-on.
pub(super) fn start_anew(port: &Entry) {
    if port.control & osc::CAPABILITY == 0 || <Arch as Aml>::keeps_pcie_links() {
        return;
    }
    port.link_start.store(0, Ordering::Relaxed);
    write(port, 0);
}

/// The functions at the other end of `port`'s link: device 0 of the bus
/// below it, all its functions.
fn far_end<'a>(
    entries: &'a [EntryRef],
    port: &Entry,
) -> impl Iterator<Item = &'a Entry> + Clone {
    let segment = port.address().segment;
    let bus = port.below.map(|(first, _)| first);
    entries.iter().map(|entry| &**entry).filter(move |entry| {
        let at = entry.address();
        at.segment == segment && Some(at.bus) == bus && at.device == 0
    })
}

/// Whether `port` is the upper end of a link that the kernel may set: one
/// with something at its other end, none of which has a driver that sets
/// it.
fn is_ours(entries: &[EntryRef], port: &Entry) -> bool {
    let mut far = far_end(entries, port).peekable();
    port.port.is_downstream()
        && port.control & osc::CAPABILITY != 0
        && far.peek().is_some()
        && !far.any(|entry| {
            DRIVERS_OWN.iter().any(|&(vendor, devices)| {
                entry.ids.0 == vendor && (devices.is_empty() || devices.contains(&entry.ids.1))
            })
        })
}

/// Sets both ends of `port`'s link to `power`; returns whether the link
/// then rests in L1.
fn set_link(entries: &[EntryRef], port: &Entry, power: Power) -> bool {
    let l1 = match power {
        Power::Save if may_use_l1(entries, port) => aspm::L1,
        _ => 0,
    };
    let wanted = |entry: &Entry| match power {
        Power::Performance => 0,
        Power::Firmware | Power::Save => entry.link_start.load(Ordering::Relaxed) | l1,
    };
    // The lower end asks for L1 and the upper one must be able to answer,
    // so the upper end is the first to have L1 and the last to lose it
    // (PCIe 6.0, 7.5.3.7).
    for entry in far_end(entries, port) {
        write(entry, wanted(entry) & read(entry));
    }
    write(port, wanted(port));
    for entry in far_end(entries, port) {
        write(entry, wanted(entry));
    }
    far_end(entries, port).chain([port]).all(|entry| wanted(entry) & aspm::L1 != 0)
}

/// Whether `port`'s link has L1 at both ends, and every endpoint below it
/// can wait for it.
fn may_use_l1(entries: &[EntryRef], port: &Entry) -> bool {
    let has_l1 = |entry: &Entry| aspm::supported(link_capabilities(entry)) & aspm::L1 != 0;
    let sound = |entry: &Entry| {
        device_capabilities(entry) & aspm::ROLE_BASED_ERRORS != 0
            && !matches!(entry.port, PortType::PcieToPci | PortType::PciToPcie)
    };
    let mut far = far_end(entries, port);
    has_l1(port)
        && far.all(|entry| has_l1(entry) && sound(entry))
        && entries
            .iter()
            .filter(|entry| entry.is_below(port))
            .filter(|entry| matches!(entry.port, PortType::Endpoint | PortType::LegacyEndpoint))
            .all(|endpoint| {
                let accepted = aspm::l1_accepted_us(device_capabilities(endpoint));
                // The switches between the two are the downstream ports
                // that lead to the endpoint from below this one.
                let switches = entries
                    .iter()
                    .filter(|entry| entry.port == PortType::Downstream)
                    .filter(|entry| entry.is_below(port) && endpoint.is_below(entry))
                    .count();
                aspm::l1_fits(accepted, l1_exit_us(entries, port), switches as u32)
            })
}

/// The most microseconds that the slower end of `port`'s link takes to
/// leave L1; `None` when it has no bound.
fn l1_exit_us(entries: &[EntryRef], port: &Entry) -> Option<u32> {
    far_end(entries, port)
        .chain([port])
        .map(|entry| aspm::l1_exit_us(link_capabilities(entry)))
        .try_fold(0, |longest, exit| exit.map(|exit| longest.max(exit)))
}

fn device_capabilities(entry: &Entry) -> u32 {
    entry.function.read32(entry.express + express::DEVICE_CAPABILITIES)
}

fn link_capabilities(entry: &Entry) -> u32 {
    entry.function.read32(entry.express + express::LINK_CAPABILITIES)
}

/// The power states `entry`'s end of its link may use now.
fn read(entry: &Entry) -> u16 {
    entry.function.read16(entry.express + express::LINK_CONTROL) & aspm::STATES
}

/// Lets `entry`'s end of its link use `states`, and no other.
fn write(entry: &Entry, states: u16) {
    let at = entry.express + express::LINK_CONTROL;
    let control = entry.function.read16(at);
    if control & aspm::STATES != states {
        entry.function.write16(at, control & !aspm::STATES | states);
    }
}
