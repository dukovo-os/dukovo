// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/bus/pci`, with the files Linux's `/sys/bus/pci` has:
//!
//! - `devices/<address>`, a directory for each function the scan found:
//!   its IDs, class and revision in hexadecimal; `numa_node`; its PCIe
//!   error files ([`crate::pcie`], ADR 0663); `label` and `index`, for an
//!   onboard device the SMBIOS tables name (ADR 0666); and, since ADR 0668,
//!   `driver`, a link to the driver that took it, or `bind_error`, the
//!   driver that knows it and why that could not set it up (ADR 0750); the
//!   speed and width of its PCIe link now and at most (`current_link_speed`,
//!   `current_link_width`, `max_link_speed`, `max_link_width`); and a
//!   bridge's `secondary_bus_number` and `subordinate_bus_number`, the
//!   first and last bus behind it;
//! - `drivers/<name>`, a directory for each driver that took a function,
//!   with a link to each it took. A driver has its crate's name
//!   (`radix-nvme`), as in `/kernel/class/net/<interface>/card`.
//! - `slots/<number>`, a directory for each slot whose card may come and
//!   go while the machine runs (ADR 0672): the card's `address`, whether
//!   one is there (`adapter`), the slot's `state`, and `power`, which root
//!   writes to let the card go and to start it; with a sensor or a light
//!   for them, `latch` and `attention`;
//! - `rescan`, which root writes `1` to, to have the kernel look again for
//!   cards in the slots, and for disks on SATA ports.
//!
//! The link and the buses are read from the function's registers when a
//! file is, as a link may be trained again at any time.

use alloc::vec::Vec;
use core::fmt::Write;

use radix_hw::pci::{Address, capability};
use radix_hw::pcie::slot::Light;
use radix_hw::pcie::{Link as PcieLink, PortType, express};
use radix_klog::TextBuf;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_vfs::synthetic::{FixedDir, Link, ListedDir, Listing};
use radix_vfs::{Error, Kind, NodeRef, Result, Text, mem, next_id};

use super::setting::{setting, trigger};
use super::value;
use crate::fs::disk::{self, Failure, Kept, PciFunction};
use crate::pcie::{self, Class, Refusal, Slot};

/// Adds `pci` to `bus`.
pub(super) fn add(bus: &FixedDir) -> Result<()> {
    let pci = bus.add_dir("pci", next_id())?;
    let devices: mem::KBox<dyn Listing> = mem::boxed(Devices)?;
    pci.add("devices", ListedDir::make(next_id(), devices)?)?;
    let drivers: mem::KBox<dyn Listing> = mem::boxed(Drivers)?;
    pci.add("drivers", ListedDir::make(next_id(), drivers)?)?;
    let slots: mem::KBox<dyn Listing> = mem::boxed(Slots)?;
    pci.add("slots", ListedDir::make(next_id(), slots)?)?;
    let look = || {
        disk::bay::rescan();
        Ok(())
    };
    pci.add("rescan", trigger(look)?)
}

/// Why a slot or a disk was not switched on or let go of, as the write
/// fails; the log says it in words.
pub(super) fn refused(why: &Refusal) -> Error {
    match why {
        Refusal::Empty => Error::NoDevice,
        Refusal::LatchOpen | Refusal::Busy | Refusal::Kept(Kept::InUse(_)) => Error::InUse,
        Refusal::Kept(Kept::Driver(_)) => Error::NotSupported,
        Refusal::Failed => Error::Io,
    }
}

/// A slot's directory's name, its number.
fn name_of_slot(slot: Slot) -> TextBuf<16> {
    let mut name = TextBuf::<16>::new();
    let _ = write!(name, "{slot}");
    name
}

/// `slots`: a directory per slot whose card may come and go.
struct Slots;

impl Listing for Slots {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for slot in pcie::slots() {
            if !f(name_of_slot(slot).as_str(), Kind::Directory) {
                return;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let slot = pcie::slots()
            .find(|&slot| name_of_slot(slot).as_str() == name)
            .ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        let Address { segment, bus, device, .. } = slot.address();
        let address = move |text: &mut Text| writeln!(text, "{segment:04x}:{bus:02x}:{device:02x}");
        dir.add("address", value(address)?)?;
        dir.add("adapter", value(move |text| writeln!(text, "{}", u8::from(slot.has_card())))?)?;
        dir.add("state", value(move |text| writeln!(text, "{}", slot.state().as_str()))?)?;
        if slot.latch_open().is_some() {
            let open = move || u8::from(slot.latch_open() == Some(true));
            dir.add("latch", value(move |text| writeln!(text, "{}", open()))?)?;
        }
        let power = move |text: &mut Text| writeln!(text, "{}", u8::from(slot.is_on()));
        let switch = move |number| match number {
            0 | 1 => slot.set_power(number == 1).map_err(|why| refused(&why)),
            _ => Err(Error::InvalidArgument),
        };
        dir.add("power", setting(power, switch)?)?;
        if slot.attention().is_some() {
            let show = move |text: &mut Text| {
                let number = match slot.attention() {
                    Some(Light::On) => 1,
                    Some(Light::Blinking) => 2,
                    _ => 0,
                };
                writeln!(text, "{number}")
            };
            let change = move |number| {
                let light = match number {
                    0 => Light::Off,
                    1 => Light::On,
                    2 => Light::Blinking,
                    _ => return Err(Error::InvalidArgument),
                };
                if slot.set_attention(light) { Ok(()) } else { Err(Error::NotSupported) }
            };
            dir.add("attention", setting(show, change)?)?;
        }
        Ok(dir)
    }
}

/// A function's directory's name, its address.
fn name_of(address: Address) -> TextBuf<16> {
    let mut name = TextBuf::<16>::new();
    let _ = write!(name, "{address}");
    name
}

/// The function whose directory is `name`.
fn named(name: &str) -> Result<PciFunction> {
    let mut found = None;
    disk::pci_functions(|function| {
        if name_of(function.address).as_str() == name {
            found = Some(function.clone());
        }
    });
    found.ok_or(Error::NotFound)
}

/// `devices`: a directory per PCI function.
struct Devices;

impl Listing for Devices {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let mut more = true;
        disk::pci_functions(|function| {
            if more {
                more = f(name_of(function.address).as_str(), Kind::Directory);
            }
        });
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let function = named(name)?;
        let PciFunction { address, vendor, device, class, revision, .. } = function;
        let dir = FixedDir::new(next_id())?;
        dir.add("vendor", value(move |text| writeln!(text, "{vendor:#06x}"))?)?;
        dir.add("device", value(move |text| writeln!(text, "{device:#06x}"))?)?;
        dir.add("class", value(move |text| writeln!(text, "{class:#08x}"))?)?;
        dir.add("revision", value(move |text| writeln!(text, "{revision:#04x}"))?)?;
        let (vendor, device) = function.subsystem;
        dir.add("subsystem_vendor", value(move |text| writeln!(text, "{vendor:#06x}"))?)?;
        dir.add("subsystem_device", value(move |text| writeln!(text, "{device:#06x}"))?)?;
        if let Some(driver) = function.driver {
            let mut target = TextBuf::<48>::new();
            let _ = write!(target, "../../drivers/{driver}");
            dir.add("driver", Link::make(next_id(), target.as_str())?)?;
        } else if let Some(Failure { driver, why, .. }) = disk::failure(address) {
            dir.add("bind_error", value(move |text| writeln!(text, "{driver}: {why}"))?)?;
        }
        add_error_files(&dir, address)?;
        if let Some((label, index)) = crate::dmi::onboard_at(address) {
            if let Some(label) = label {
                dir.add("label", value(move |text| writeln!(text, "{label}"))?)?;
            }
            dir.add("index", value(move |text| writeln!(text, "{index}"))?)?;
        }
        add_link_files(&dir, &function)?;
        add_bus_files(&dir, &function)?;
        // Read when asked: uACPI gives the nodes after the scan lists the
        // function.
        dir.add(
            "numa_node",
            value(move |text| match disk::numa_node(&function) {
                Some(node) => writeln!(text, "{node}"),
                None => writeln!(text, "-1"),
            })?,
        )?;
        Ok(dir)
    }
}

/// The most the PCIe link of `function` can do, and what it runs at now;
/// `None` for a function without one, or that no longer answers.
fn link(function: &PciFunction) -> Option<(PcieLink, PcieLink)> {
    let now = function.now()?;
    let express = now.find_capability(capability::EXPRESS)?;
    if !PortType::of(now.read16(express + express::CAPABILITIES)).has_link() {
        return None;
    }
    let most = PcieLink::most(now.read32(express + express::LINK_CAPABILITIES));
    (most.width != 0).then(|| (most, PcieLink::now(now.read16(express + express::LINK_STATUS))))
}

/// The speed and width of `function`'s PCIe link, if it has one.
fn add_link_files(dir: &FixedDir, function: &PciFunction) -> Result<()> {
    let Some((most, _)) = link(function) else { return Ok(()) };
    dir.add("max_link_speed", value(move |text| writeln!(text, "{}", most.speed()))?)?;
    dir.add("max_link_width", value(move |text| writeln!(text, "{}", most.width))?)?;
    // One that no longer answers has a link that is down.
    let down = PcieLink { generation: 0, width: 0 };
    let now = move |function: &PciFunction| link(function).map_or(down, |(_, now)| now);
    let of = function.clone();
    dir.add("current_link_speed", value(move |text| writeln!(text, "{}", now(&of).speed()))?)?;
    let of = function.clone();
    dir.add("current_link_width", value(move |text| writeln!(text, "{}", now(&of).width))?)?;
    Ok(())
}

/// The first and last bus behind `function`, if it is a bridge.
fn add_bus_files(dir: &FixedDir, function: &PciFunction) -> Result<()> {
    let Some(bridge) = function.now() else { return Ok(()) };
    let (Some(first), Some(last)) = (bridge.secondary_bus(), bridge.subordinate_bus()) else {
        return Ok(());
    };
    dir.add("secondary_bus_number", value(move |text| writeln!(text, "{first}"))?)?;
    dir.add("subordinate_bus_number", value(move |text| writeln!(text, "{last}"))?)?;
    Ok(())
}

/// A PCI function's error files (ADR 0663): `error_state` on every one,
/// Linux's `aer_dev_*` counts and `aer_owner` on one with an AER
/// capability, and a root port's `aer_rootport_total_err_*`.
fn add_error_files(dir: &FixedDir, address: Address) -> Result<()> {
    dir.add(
        "error_state",
        value(move |text| {
            writeln!(text, "{}", if pcie::failed(address) { "failed" } else { "normal" })
        })?,
    )?;
    let files = pcie::files(address);
    if files.counts {
        for (name, class) in [
            ("aer_dev_correctable", Class::Correctable),
            ("aer_dev_nonfatal", Class::Nonfatal),
            ("aer_dev_fatal", Class::Fatal),
        ] {
            dir.add(name, value(move |text| pcie::write_counts(address, class, text))?)?;
        }
        dir.add("aer_owner", value(move |text| writeln!(text, "{}", pcie::owner(address)))?)?;
    }
    if files.root {
        for (name, class) in [
            ("aer_rootport_total_err_cor", Class::Correctable),
            ("aer_rootport_total_err_fatal", Class::Fatal),
            ("aer_rootport_total_err_nonfatal", Class::Nonfatal),
        ] {
            dir.add(
                name,
                value(move |text| writeln!(text, "{}", pcie::root_total(address, class)))?,
            )?;
        }
    }
    Ok(())
}
/// `drivers`: a directory per driver that took a function.
struct Drivers;

/// The drivers that took a function, each once, in the order the scan
/// found their first.
fn drivers() -> Vec<&'static str, Kmalloc> {
    let mut found = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    disk::pci_functions(|function| {
        if let Some(driver) = function.driver
            && !found.contains(&driver)
            && found.try_reserve(1).is_ok()
        {
            let _ = found.push_within_capacity(driver);
        }
    });
    found
}

impl Listing for Drivers {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for driver in drivers() {
            if !f(driver, Kind::Directory) {
                break;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let driver = drivers().into_iter().find(|&driver| driver == name);
        let taken: mem::KBox<dyn Listing> = mem::boxed(Taken(driver.ok_or(Error::NotFound)?))?;
        ListedDir::make(next_id(), taken)
    }
}

/// `drivers/<name>`: a link to each function the driver of that name took.
struct Taken(&'static str);

impl Listing for Taken {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let mut more = true;
        disk::pci_functions(|function| {
            if more && function.driver == Some(self.0) {
                more = f(name_of(function.address).as_str(), Kind::Symlink);
            }
        });
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let function = named(name)?;
        if function.driver != Some(self.0) {
            return Err(Error::NotFound);
        }
        let mut target = TextBuf::<48>::new();
        let _ = write!(target, "../../devices/{name}");
        Link::make(next_id(), target.as_str())
    }
}
