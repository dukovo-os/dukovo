// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `hardware devices` says: every PCI function and USB device the
//! kernel found, each with what it is to the system, the driver that took
//! it where the system can tell, its state and where it is.
//!
//! The driver of a PCI function is the one its `driver` link names. A
//! function with no link has none, and where a driver knows it and could not
//! set it up its `bind_error` says why. A network card's link state is told by
//! `class/net/*/card`, a USB controller's by its root hubs' serial number,
//! and a USB interface has a link to the driver that took it, or has none.
//! Where each function sits, its NUMA node and whether its link runs at what
//! it can, [`super::pci_place`] tells.
//!
//! A disk is named on its controller only where the kernel's names leave no
//! doubt: the kernel names a SATA and a USB disk alike (`sda`), so the
//! `sd` disks are a SATA controller's only when it is the only one and no
//! USB interface is taken by a mass storage driver.
//!
//! Bridges, hubs and the chipset's functions that take no driver work and
//! need nothing, so they are `hidden`: the page folds them.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sysapi::mounts;

use crate::admin_about;
use crate::lspci::{self, Function, Ids, vendor_device};
use crate::lsusb::{self, Device as UsbDevice, RootHub};

use super::pci_place::{Link, Places};

/// Where the kernel lists the disks, the network interfaces and the PCI
/// functions and USB devices.
const BLOCKS: &str = "/kernel/block";
const NET: &str = "/kernel/class/net";

/// The drivers whose disks are named on their controller.
const AHCI: &str = "radix-ahci";
const NVME: &str = "radix-nvme";
const MEGARAID: &str = "radix-megaraid";
/// The kernel's word for a display whose screen the firmware set up.
const FIRMWARE_SCREEN: &str = "simple-framebuffer";

/// A PCI function's base class and subclass for a USB controller, and
/// the base classes of the rest.
const USB_CONTROLLER: (u8, u8) = (0x0c, 0x03);
const STORAGE: u8 = 0x01;
const NETWORK: u8 = 0x02;
const DISPLAY: u8 = 0x03;
const BRIDGE: u8 = 0x06;
/// A USB interface's class for a hub.
const HUB: u8 = 0x09;
/// The classes of USB interfaces a device works without a driver for: a
/// keyboard's second one for its extra keys, and those that are the maker's
/// own or for loading firmware, of which nothing says what they are.
const SPARE: [u8; 3] = [0x03, 0xfe, 0xff];

/// Where each source is, so that tests can read their own.
pub(crate) struct Sources {
    pci: PathBuf,
    usb: PathBuf,
    net: PathBuf,
    blocks: PathBuf,
    pci_ids: PathBuf,
    usb_ids: PathBuf,
    slots: PathBuf,
    raid: PathBuf,
}

impl Sources {
    /// Where the system keeps them.
    pub(crate) fn system() -> Sources {
        Sources::of(&admin_about::Sources::machine())
    }

    /// Where `machine` keeps them.
    pub(crate) fn of(machine: &admin_about::Sources) -> Sources {
        Sources {
            pci: machine.at(lspci::DEVICES),
            usb: machine.at(lsusb::DEVICES),
            net: machine.at(NET),
            blocks: machine.at(BLOCKS),
            pci_ids: machine.at(lspci::IDS),
            usb_ids: machine.at(lsusb::IDS),
            slots: machine.at("/kernel/firmware/slots"),
            raid: machine.at(crate::raid::ROOT),
        }
    }
}

/// What `hardware devices --json` says.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Devices {
    /// The version of this document: 1.
    format: u32,
    devices: Vec<Device>,
}

/// The part of the page a device is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Group {
    Network,
    Storage,
    Usb,
    Display,
    Other,
}

/// How a device is doing, where that can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum State {
    /// Its driver took it, and it is in use.
    #[serde(rename = "working")]
    Working,
    /// A network card whose link is down.
    #[serde(rename = "no-link")]
    NoLink,
    /// No driver took it.
    #[serde(rename = "no-driver")]
    NoDriver,
    /// A driver knows it and could not set it up.
    #[serde(rename = "failed")]
    Failed,
    /// A display whose screen shows as the firmware set it up, with no
    /// driver of its own.
    #[serde(rename = "basic")]
    Basic,
}

/// A PCI function or a USB device.
#[derive(Debug, PartialEq, Serialize)]
struct Device {
    group: Group,
    /// What it is called: the vendor's and the device's names, or their
    /// numbers when the databases do not know them.
    name: String,
    /// Its vendor and device numbers, `8086:1533`; the numbers a report
    /// may carry, never a serial.
    ids: String,
    /// What kind of thing it is, `Ethernet controller`; null where the
    /// database has no word.
    class: Option<String>,
    /// What it is to the system: `net1`, or `sda, sdb`.
    system: Vec<String>,
    /// The driver that took it; null where none is told of.
    driver: Option<String>,
    /// Whether the system says anything of its driver: false is "not
    /// told", true with a null driver is "none took it".
    driver_told: bool,
    state: Option<State>,
    /// Why its driver could not set it up.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// Its address: `PCI 0000:03:00.0`, `USB 1-3.2`.
    #[serde(rename = "where")]
    address: String,
    /// Where it sits on the machine: `PCIe Slot 3`, `On the board`.
    place: Option<String>,
    /// The NUMA node it is wired to.
    node: Option<u32>,
    link: Option<Link>,
    /// The version of its firmware, where it says.
    firmware: Option<String>,
    /// Whether the page folds it away: what works and needs nothing.
    hidden: bool,
    /// What the kernel counted of its PCIe errors and whether it stopped
    /// it; only on a PCI function that has error counts or has failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pcie_errors: Option<PcieErrors>,
}

/// Who handles a function's PCIe errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Owner {
    Kernel,
    Firmware,
}

/// A PCI function's PCIe errors since boot (radix-sysfs(5): `aer_owner`,
/// `aer_dev_*` and `error_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct PcieErrors {
    /// Who handles them; null where the function has no error reporting.
    owner: Option<Owner>,
    corrected: u64,
    nonfatal: u64,
    fatal: u64,
    /// Whether the kernel marked the function failed after a fatal error.
    failed: bool,
}

impl PcieErrors {
    fn any(&self) -> bool {
        self.corrected + self.nonfatal + self.fatal > 0
    }
}

/// The count on the `key` line of an `aer_dev_*` file: `TOTAL_ERR_COR 3`.
fn total(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(' ')?.trim().parse().ok())
        .unwrap_or(0)
}

/// Whether the kernel marked the function whose folder is `dir` failed
/// after a fatal PCIe error. Its driver link stays.
fn marked_failed(dir: &Path) -> bool {
    fs::read_to_string(dir.join("error_state")).is_ok_and(|state| state.trim() == "failed")
}

/// The PCIe errors of the function whose folder is `dir`; none when it has
/// neither error counts nor a failed state.
fn pcie_errors(dir: &Path) -> Option<PcieErrors> {
    let read = |file: &str| fs::read_to_string(dir.join(file)).ok();
    let counted = read("aer_dev_correctable");
    let failed = marked_failed(dir);
    if counted.is_none() && !failed {
        return None;
    }
    let owner = read("aer_owner").and_then(|owner| match owner.trim() {
        "kernel" => Some(Owner::Kernel),
        "firmware" => Some(Owner::Firmware),
        _ => None,
    });
    Some(PcieErrors {
        owner,
        corrected: counted.map_or(0, |text| total(&text, "TOTAL_ERR_COR")),
        nonfatal: read("aer_dev_nonfatal").map_or(0, |text| total(&text, "TOTAL_ERR_NONFATAL")),
        fatal: read("aer_dev_fatal").map_or(0, |text| total(&text, "TOTAL_ERR_FATAL")),
        failed,
    })
}

/// A network card, as `class/net/NAME/card` and `operstate` say it.
struct Card {
    name: String,
    bus: Option<String>,
    firmware: Option<String>,
    link_down: bool,
}

/// The cards in `dir` that say they are on a bus.
fn cards(dir: &Path) -> Vec<Card> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<Card> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let text = fs::read_to_string(entry.path().join("card")).ok()?;
            let line = |key: &str| {
                text.lines().find_map(|line| {
                    let value = line.strip_prefix(key)?.strip_prefix(' ')?.trim();
                    (!value.is_empty()).then(|| value.to_string())
                })
            };
            let state = fs::read_to_string(entry.path().join("operstate")).ok();
            Some(Card {
                name,
                bus: line("bus"),
                firmware: line("firmware"),
                link_down: state.is_some_and(|state| state.trim() == "down"),
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// The whole disks in `dir`: those that are neither partitions nor unlocked
/// devices.
fn disks(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| !entry.path().join("partition").exists())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| mounts::under(name).is_none())
        .collect();
    names.sort();
    names
}

/// What is known of the machine's parts while its PCI functions are told.
struct Known {
    cards: Vec<Card>,
    roots: Vec<RootHub>,
    disks: Vec<String>,
    /// How many functions the AHCI, NVMe and MegaRAID drivers took.
    ahci: usize,
    nvme: usize,
    megaraid: usize,
    /// Whether a USB interface is taken by a mass storage driver, which
    /// names its disk `sd` too.
    usb_disks: bool,
}

/// What a PCI function is called: the vendor's and the device's names, or
/// their numbers when the databases do not know them.
pub(crate) fn pci_name(f: &Function, names: &lspci::Names) -> String {
    let vendor = names.vendors.get(&f.vendor).map(String::as_str);
    let device = names.devices.get(&(f.vendor, f.device)).map(String::as_str);
    vendor_device(vendor, device, (f.vendor, f.device), Ids::Names)
}

/// The firmware's version of the NVMe disk or the network card in `system`,
/// or of the one RAID controller, where the kernel says it.
fn firmware_of(
    sources: &Sources,
    driver: &str,
    system: &[String],
    known: &Known,
) -> Option<String> {
    match driver {
        NVME => {
            let text = fs::read_to_string(
                sources.blocks.join(system.first()?).join("device/firmware_rev"),
            )
            .ok()?;
            Some(text.trim().to_string()).filter(|text| !text.is_empty())
        }
        MEGARAID if known.megaraid == 1 => {
            let controllers = crate::raid::read(&sources.raid);
            let [only] = controllers.as_slice() else { return None };
            only.controller.package.clone().or_else(|| only.controller.firmware.clone())
        }
        _ => {
            let is_its = |card: &&Card| system.contains(&card.name);
            known.cards.iter().find(is_its)?.firmware.clone()
        }
    }
}

/// Whether a function of `class` works without a driver: a bridge, an
/// IOMMU, which the kernel sets up as it starts, the interrupt controllers,
/// timers and the like of a chipset, but its SD card reader (08 05), and
/// what counts or measures for whoever asks.
fn needs_no_driver(class: (u8, u8)) -> bool {
    match class {
        (0x08, subclass) => subclass != 0x05,
        (BRIDGE | 0x13, _) | (0x11, 0x01) => true,
        _ => false,
    }
}

/// The device a PCI function is.
fn pci_device(f: &Function, names: &lspci::Names, known: &Known) -> Device {
    let address = f.address();
    let class = (f.base_class(), f.subclass());
    let group = match class {
        USB_CONTROLLER => Group::Usb,
        (NETWORK, _) => Group::Network,
        (STORAGE, _) => Group::Storage,
        (DISPLAY, _) => Group::Display,
        _ => Group::Other,
    };
    let mut found = Device {
        group,
        name: pci_name(f, names),
        ids: format!("{:04x}:{:04x}", f.vendor, f.device),
        class: names.class(f).map(str::to_string),
        system: Vec::new(),
        driver: f.driver.clone(),
        driver_told: true,
        state: None,
        error: None,
        address: format!("PCI {address}"),
        place: None,
        node: None,
        link: None,
        firmware: None,
        hidden: f.base_class() == BRIDGE || f.driver.is_none() && needs_no_driver(class),
        pcie_errors: None,
    };
    if let Some(failure) = &f.bind_error {
        let (driver, why) = failure.split_once(": ").unwrap_or((failure, ""));
        found.driver = Some(driver.to_string());
        found.state = Some(State::Failed);
        found.error = Some(why.to_string()).filter(|why| !why.is_empty());
        found.hidden = false;
        return found;
    }
    // One that needs no driver and has none has no state.
    found.state = match found.driver.as_deref() {
        Some(FIRMWARE_SCREEN) => Some(State::Basic),
        Some(_) => Some(State::Working),
        None => (!found.hidden).then_some(State::NoDriver),
    };
    let disks_of = |prefix: &str| {
        known.disks.iter().filter(|disk| disk.starts_with(prefix)).cloned().collect()
    };
    if group == Group::Network {
        if let Some(card) = known.cards.iter().find(|card| card.bus.as_deref() == Some(&address)) {
            if card.link_down {
                found.state = Some(State::NoLink);
            }
            found.system = vec![card.name.clone()];
        }
    } else if found.driver.as_deref() == Some(AHCI) && known.ahci == 1 && !known.usb_disks {
        found.system = disks_of("sd");
    } else if found.driver.as_deref() == Some(NVME) && known.nvme == 1 {
        found.system = disks_of("nvme");
    } else if group == Group::Usb {
        let roots = known.roots.iter().filter(|r| r.controller.as_deref() == Some(&address));
        found.system = roots.map(|root| format!("usb{}", root.bus)).collect();
    }
    found
}

/// The device a USB device is: named as lsusb names it, with the drivers of
/// its interfaces.
fn usb_device(d: &UsbDevice, names: &lsusb::Names) -> Device {
    let vendor = names.vendors.get(&d.vendor).or(d.manufacturer.as_ref());
    let product = names.products.get(&(d.vendor, d.product)).or(d.name.as_ref());
    let name = match (vendor, product) {
        (Some(vendor), Some(product)) if product.starts_with(vendor.as_str()) => product.clone(),
        (Some(vendor), Some(product)) => format!("{vendor} {product}"),
        (None, Some(product)) => product.clone(),
        (Some(vendor), None) => format!("{vendor} device"),
        (None, None) => format!("USB device {:04x}:{:04x}", d.vendor, d.product),
    };
    let mut drivers: Vec<&str> = Vec::new();
    for driver in d.interfaces.iter().filter_map(|interface| interface.driver.as_deref()) {
        if !drivers.contains(&driver) {
            drivers.push(driver);
        }
    }
    // A camera whose microphone alone has a driver has none.
    let whole = d.interfaces.iter().all(|interface| {
        let class = interface.class;
        SPARE.contains(&class)
            || d.interfaces.iter().any(|other| other.class == class && other.driver.is_some())
    });
    let working = whole && !drivers.is_empty();
    let ports: Vec<String> = d.ports.iter().map(u8::to_string).collect();
    Device {
        group: Group::Usb,
        name,
        ids: format!("{:04x}:{:04x}", d.vendor, d.product),
        class: d
            .interfaces
            .first()
            .and_then(|interface| names.classes.get(&interface.class))
            .cloned(),
        system: Vec::new(),
        driver: (!drivers.is_empty()).then(|| drivers.join(", ")),
        driver_told: true,
        state: Some(if working { State::Working } else { State::NoDriver }),
        error: None,
        address: format!("USB {}-{}", d.bus, ports.join(".")),
        place: None,
        node: None,
        link: None,
        firmware: None,
        hidden: d.hub_ports > 0 || d.interfaces.iter().any(|interface| interface.class == HUB),
        pcie_errors: None,
    }
}

/// The PCI functions and USB devices the kernel lists, what the databases
/// call them, and what else is known of the machine.
struct Lists {
    functions: Vec<Function>,
    pci_names: lspci::Names,
    usb: Vec<UsbDevice>,
    usb_names: lsusb::Names,
    known: Known,
}

fn read(sources: &Sources) -> Lists {
    let functions = lspci::functions(&sources.pci).unwrap_or_default();
    let (roots, usb) = lsusb::read_devices(&sources.usb).unwrap_or_default();
    let pci_names =
        lspci::Names::read(&fs::read_to_string(&sources.pci_ids).unwrap_or_default(), &functions);
    let usb_names =
        lsusb::Names::read(&fs::read_to_string(&sources.usb_ids).unwrap_or_default(), &usb);
    let count = |name| functions.iter().filter(|f| f.driver.as_deref() == Some(name)).count();
    let known = Known {
        cards: cards(&sources.net),
        disks: disks(&sources.blocks),
        ahci: count(AHCI),
        nvme: count(NVME),
        megaraid: count(MEGARAID),
        usb_disks: usb
            .iter()
            .flat_map(|d| &d.interfaces)
            .any(|interface| matches!(interface.driver.as_deref(), Some("usb-storage" | "uas"))),
        roots,
    };
    Lists { functions, pci_names, usb, usb_names, known }
}

/// The bus a [`Part`] is on, with what a profile says of a device there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bus {
    Pci {
        /// The vendor and device of the card or machine it is part of.
        subsystem: Option<(u16, u16)>,
        class: (u8, u8),
    },
    Usb {
        /// Its class, and its interfaces' where they have their own.
        classes: Vec<u8>,
        /// Whether it can be unplugged, by itself or with a hub it is on,
        /// where its port and those of its hubs say.
        removable: Option<bool>,
    },
}

/// A PCI function or a USB device as a hardware profile lists it (ADR
/// 0750): the driver and the state are those `hardware devices` says, and
/// there is no address, no serial number and no name of an interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) bus: Bus,
    pub(crate) vendor: u16,
    pub(crate) device: u16,
    pub(crate) driver: Option<String>,
    /// None for one without a driver that needs none, as a bridge.
    pub(crate) state: Option<State>,
    /// What it is called, what kind of thing it is, and why its driver
    /// could not set it up: for the person who reads the profile, and not
    /// part of it.
    pub(crate) name: String,
    pub(crate) class: Option<String>,
    pub(crate) error: Option<String>,
}

/// Whether `device` can be unplugged from the machine: it can if it or a
/// hub of `all` it is on can, and it cannot if each says so.
fn unplugs(device: &UsbDevice, all: &[UsbDevice]) -> Option<bool> {
    let way = all
        .iter()
        .filter(|d| d.bus == device.bus && device.ports.starts_with(&d.ports))
        .map(|d| d.removable)
        .collect::<Vec<_>>();
    if way.contains(&Some(true)) {
        return Some(true);
    }
    (way.len() == device.ports.len() && !way.contains(&None)).then_some(false)
}

/// The PCI functions and USB devices of `sources`, without the root hubs,
/// which are their controllers' own.
pub(crate) fn parts(sources: &Sources) -> Vec<Part> {
    let lists = read(sources);
    let part = |bus, vendor, device, driver, shown: Device| Part {
        bus,
        vendor,
        device,
        driver,
        state: shown.state,
        name: shown.name,
        class: shown.class,
        error: shown.error,
    };
    let pci = lists.functions.iter().map(|f| {
        let mut shown = pci_device(f, &lists.pci_names, &lists.known);
        if shown.state != Some(State::Failed) && marked_failed(&sources.pci.join(f.address())) {
            shown.state = Some(State::Failed);
            shown.error = Some("the kernel stopped it after a fatal PCIe error".into());
        }
        let bus = Bus::Pci { subsystem: f.subsystem, class: (f.base_class(), f.subclass()) };
        part(bus, f.vendor, f.device, shown.driver.clone(), shown)
    });
    let usb = lists.usb.iter().map(|d| {
        let own = Some(d.class).filter(|&class| class != 0);
        let classes = own.into_iter().chain(d.interfaces.iter().map(|i| i.class)).collect();
        let bus = Bus::Usb { classes, removable: unplugs(d, &lists.usb) };
        let shown = usb_device(d, &lists.usb_names);
        // The first interface's driver stands for a device of several.
        let driver = d
            .interfaces
            .iter()
            .find_map(|interface| interface.driver.clone())
            .filter(|_| shown.state != Some(State::NoDriver));
        part(bus, d.vendor, d.product, driver, shown)
    });
    pci.chain(usb).collect()
}

/// What the machine's devices are, read from `sources`.
pub(crate) fn gather(sources: &Sources) -> Devices {
    let Lists { functions, pci_names, usb, usb_names, known } = read(sources);
    let places = Places::read(&sources.pci, &sources.slots);
    let mut devices: Vec<Device> = functions
        .iter()
        .map(|f| {
            let address = f.address();
            let dir = sources.pci.join(&address);
            let mut device = pci_device(f, &pci_names, &known);
            device.place = places.place(&address);
            device.link = places.link(&address);
            device.node = fs::read_to_string(dir.join("numa_node"))
                .ok()
                .and_then(|node| node.trim().parse().ok());
            device.firmware = f
                .driver
                .as_deref()
                .and_then(|driver| firmware_of(sources, driver, &device.system, &known));
            device.pcie_errors = pcie_errors(&dir);
            // A bridge that has had errors does not "need nothing".
            if device.pcie_errors.is_some_and(|errors| errors.failed || errors.any()) {
                device.hidden = false;
            }
            device
        })
        .collect();
    devices.extend(usb.iter().map(|d| usb_device(d, &usb_names)));
    Devices { format: 1, devices }
}

impl Devices {
    /// The JSON the command prints, on one line.
    ///
    /// # Errors
    ///
    /// The words of the writer's refusal, which a document of these types
    /// does not give.
    pub(crate) fn json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// The text a terminal shows: each group, a line for each device in
    /// it, then how many that need nothing are left out.
    pub(crate) fn text(&self) -> String {
        let groups = [
            (Group::Network, "Network"),
            (Group::Storage, "Storage"),
            (Group::Usb, "USB"),
            (Group::Display, "Display"),
            (Group::Other, "Other"),
        ];
        let mut text = String::new();
        for (group, title) in groups {
            let shown: Vec<&Device> =
                self.devices.iter().filter(|d| d.group == group && !d.hidden).collect();
            if shown.is_empty() {
                continue;
            }
            if !text.is_empty() {
                text.push('\n');
            }
            let _ = writeln!(text, "{title}");
            for device in shown {
                let _ = writeln!(text, "  {}", device.line());
            }
        }
        let hidden = self.devices.iter().filter(|d| d.hidden).count();
        if hidden > 0 {
            let _ = write!(
                text,
                "\n{hidden} bridges, hubs and parts of the chipset that work and need nothing are \
                 not listed.\n"
            );
        }
        if text.is_empty() {
            return "The kernel found no device.\n".to_string();
        }
        text
    }

    /// What follows the text on a machine with a device that no driver
    /// took: where to tell the developers which (ADR 0750).
    pub(crate) fn share_line(&self) -> Option<String> {
        let count = self.devices.iter().filter(|d| d.state == Some(State::NoDriver)).count();
        let (devices, which) = match count {
            0 => return None,
            1 => ("device has", "one"),
            _ => ("devices have", "ones"),
        };
        Some(format!(
            "{count} {devices} no driver. \"hardware share\" tells the Dukovo developers which \
             {which}, and shows every line first."
        ))
    }
}

impl Device {
    /// The device as one line: its name, what it is to the system, its
    /// driver and state, and where it is.
    fn line(&self) -> String {
        let driver = match (&self.driver, self.driver_told) {
            (Some(driver), _) => format!("driver {driver}"),
            (None, true) => "no driver".to_string(),
            (None, false) => "driver not told".to_string(),
        };
        let state = match self.state {
            Some(State::Working) => ", working",
            Some(State::NoLink) => ", no link",
            Some(State::Failed) => ", failed",
            Some(State::Basic) => ", the screen as the firmware set it up",
            // A USB device with a driver for one thing it is alone.
            Some(State::NoDriver) if self.driver.is_some() => ", none for the rest of it",
            Some(State::NoDriver) | None => "",
        };
        let why = self.error.as_ref().map_or_else(String::new, |why| format!(" ({why})"));
        let system = if self.system.is_empty() {
            String::new()
        } else {
            format!(" as {}", self.system.join(", "))
        };
        let mut line =
            format!("{} ({}){system}: {driver}{state}{why}; {}", self.name, self.ids, self.address);
        if let Some(place) = &self.place {
            let _ = write!(line, ", {place}");
        }
        if let Some(narrow) = self.link.as_ref().and_then(|link| link.narrow.as_deref()) {
            let _ = write!(line, "; {narrow}");
        }
        if let Some(errors) = self.pcie_errors {
            if errors.any() {
                let parts: Vec<String> = [
                    (errors.corrected, "corrected"),
                    (errors.nonfatal, "non-fatal"),
                    (errors.fatal, "fatal"),
                ]
                .into_iter()
                .filter(|(count, _)| *count > 0)
                .map(|(count, word)| format!("{count} {word}"))
                .collect();
                let _ = write!(line, "; errors: {}", parts.join(", "));
            }
            if errors.failed {
                line.push_str("; FAILED");
            }
        }
        line
    }
}

/// A PCI function the kernel marked failed after a fatal PCIe error.
pub(crate) struct Failed {
    pub(crate) address: String,
    pub(crate) name: String,
}

/// Where each PCI function is, with what it is called.
pub(crate) struct Named(Vec<(String, &'static str, String, String)>);

impl Named {
    /// The kind of place, the place and the name of the function at
    /// `address`: `slot`, or `board` for one built onto the machine.
    pub(crate) fn find(&self, address: &str) -> Option<(&'static str, &str, &str)> {
        let (_, kind, place, name) = self.0.iter().find(|(a, ..)| a == address)?;
        Some((kind, place, name))
    }
}

/// The places of the PCI functions of `sources` that have one.
pub(crate) fn places(sources: &Sources) -> Named {
    let places = Places::read(&sources.pci, &sources.slots);
    Named(
        gather(sources)
            .devices
            .into_iter()
            .filter_map(|device| {
                let address = device.address.strip_prefix("PCI ")?.to_string();
                let kind = if places.in_slot(&address) { "slot" } else { "board" };
                Some((address, kind, device.place?, device.name))
            })
            .collect(),
    )
}

/// The PCI functions of `sources` that are marked failed.
pub(crate) fn failed(sources: &Sources) -> Vec<Failed> {
    gather(sources)
        .devices
        .into_iter()
        .filter(|device| device.pcie_errors.is_some_and(|errors| errors.failed))
        .filter_map(|device| {
            let address = device.address.strip_prefix("PCI ")?.to_string();
            Some(Failed { address, name: device.name })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// A folder with the machine's layout, which a test fills in.
    struct Machine {
        root: PathBuf,
    }

    impl Machine {
        fn new(call: &str) -> Machine {
            let root = std::env::temp_dir()
                .join(format!("hardware-devices-{call}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Machine { root }
        }

        fn sources(&self) -> Sources {
            Sources {
                pci: self.root.join("pci"),
                usb: self.root.join("usb"),
                net: self.root.join("net"),
                blocks: self.root.join("block"),
                pci_ids: self.root.join("pci.ids"),
                usb_ids: self.root.join("usb.ids"),
                slots: self.root.join("slots"),
                raid: self.root.join("raid"),
            }
        }

        fn put(&self, path: &str, text: &str) {
            let file = self.root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        /// A PCI function.
        fn function(&self, address: &str, vendor: u16, device: u16, class: u32) {
            self.put(&format!("pci/{address}/vendor"), &format!("{vendor:#06x}\n"));
            self.put(&format!("pci/{address}/device"), &format!("{device:#06x}\n"));
            self.put(&format!("pci/{address}/class"), &format!("{class:#08x}\n"));
        }

        /// The `driver` link of a function the driver `name` took.
        fn bind(&self, address: &str, name: &str) {
            let link = self.root.join(format!("pci/{address}/driver"));
            std::os::unix::fs::symlink(format!("../../drivers/{name}"), link).unwrap();
        }

        fn disk(&self, name: &str) {
            self.put(&format!("block/{name}/size"), "100\n");
        }

        /// A network card on `bus`, whose link is `state`.
        fn card(&self, name: &str, driver: &str, bus: &str, state: &str) {
            self.put(
                &format!("net/{name}/card"),
                &format!("driver {driver}\nmodel Intel I210\nbus {bus}\nreceive_slots 256\n"),
            );
            self.put(&format!("net/{name}/operstate"), &format!("{state}\n"));
        }

        /// A USB device, with the next number, as the kernel numbers them:
        /// devices are listed by it, and a folder's entries have no order.
        fn usb_device(&self, name: &str, ids: (u16, u16), hub_ports: u8, product: &str) {
            let bus: u8 = name.split('-').next().unwrap().parse().unwrap();
            let is_device =
                |entry: &fs::DirEntry| !entry.file_name().to_string_lossy().contains(':');
            let before = fs::read_dir(self.root.join("usb"))
                .map_or(0, |entries| entries.flatten().filter(is_device).count());
            self.put(&format!("usb/{name}/idVendor"), &format!("{:04x}\n", ids.0));
            self.put(&format!("usb/{name}/idProduct"), &format!("{:04x}\n", ids.1));
            self.put(&format!("usb/{name}/devnum"), &format!("{}\n", 2 + before));
            self.put(&format!("usb/{name}/busnum"), &format!("{bus}\n"));
            self.put(&format!("usb/{name}/maxchild"), &format!("{hub_ports}\n"));
            self.put(&format!("usb/{name}/speed"), "480\n");
            self.put(&format!("usb/{name}/product"), &format!("{product}\n"));
        }

        /// An interface of a USB device, taken by `driver` or by none.
        fn interface(&self, device: &str, class: u8, driver: Option<&str>) {
            self.interface_as(&format!("{device}:1.0"), class, driver);
        }

        /// The same for the interface `name`, `1-3:1.2`.
        fn interface_as(&self, name: &str, class: u8, driver: Option<&str>) {
            let number = name.rsplit('.').next().unwrap();
            self.put(&format!("usb/{name}/bInterfaceNumber"), &format!("0{number}\n"));
            self.put(&format!("usb/{name}/bInterfaceClass"), &format!("{class:02x}\n"));
            if let Some(driver) = driver {
                self.put(&format!("usbdrivers/{driver}/.keep"), "");
                std::os::unix::fs::symlink(
                    self.root.join("usbdrivers").join(driver),
                    self.root.join("usb").join(name).join("driver"),
                )
                .unwrap();
            }
        }

        fn root_hub(&self, bus: u8, product: &str, controller: &str) {
            let name = format!("usb{bus}");
            self.put(&format!("usb/{name}/maxchild"), "4\n");
            self.put(&format!("usb/{name}/speed"), "5000\n");
            self.put(&format!("usb/{name}/product"), &format!("{product}\n"));
            self.put(&format!("usb/{name}/serial"), &format!("{controller}\n"));
        }
    }

    fn found(machine: &Machine) -> Value {
        serde_json::from_str(&gather(&machine.sources()).json().unwrap()).unwrap()
    }

    fn by_place<'a>(value: &'a Value, place: &str) -> &'a Value {
        value["devices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|device| device["where"] == json!(place))
            .unwrap_or_else(|| panic!("no device at {place}: {value}"))
    }

    /// The files of a function's error counts, as the kernel writes them.
    fn aer(machine: &Machine, address: &str, owner: &str, counts: (u64, u64, u64)) {
        machine.put(&format!("pci/{address}/aer_owner"), &format!("{owner}\n"));
        machine.put(
            &format!("pci/{address}/aer_dev_correctable"),
            &format!("RxErr 0\nBadTLP {0}\nTOTAL_ERR_COR {0}\n", counts.0),
        );
        machine.put(
            &format!("pci/{address}/aer_dev_nonfatal"),
            &format!("CmpltTO {0}\nTOTAL_ERR_NONFATAL {0}\n", counts.1),
        );
        machine.put(
            &format!("pci/{address}/aer_dev_fatal"),
            &format!("DLP {0}\nTOTAL_ERR_FATAL {0}\n", counts.2),
        );
    }

    #[test]
    fn a_device_without_error_files_has_no_pcie_errors_field() {
        let machine = Machine::new("noaer");
        machine.function("0000:03:00.0", 0x8086, 0x1533, 0x020000);
        machine.put("pci/0000:03:00.0/error_state", "normal\n");
        let value = found(&machine);
        assert!(by_place(&value, "PCI 0000:03:00.0").get("pcie_errors").is_none());
    }

    #[test]
    fn the_counts_come_from_the_total_lines() {
        let machine = Machine::new("counts");
        machine.function("0000:03:00.0", 0x8086, 0x10d3, 0x020000);
        aer(&machine, "0000:03:00.0", "kernel", (2, 1, 0));
        machine.put("pci/0000:03:00.0/error_state", "normal\n");
        let value = found(&machine);
        assert_eq!(
            by_place(&value, "PCI 0000:03:00.0")["pcie_errors"],
            json!({"owner": "kernel", "corrected": 2, "nonfatal": 1, "fatal": 0, "failed": false})
        );
        let text = gather(&machine.sources()).text();
        assert!(text.contains("; PCI 0000:03:00.0; errors: 2 corrected, 1 non-fatal\n"), "{text}");
        assert!(!text.contains("FAILED"), "{text}");
    }

    #[test]
    fn firmware_owned_and_clean_counts_show_no_errors_line() {
        let machine = Machine::new("firmware");
        machine.function("0000:03:00.0", 0x8086, 0x10d3, 0x020000);
        aer(&machine, "0000:03:00.0", "firmware", (0, 0, 0));
        let devices = gather(&machine.sources());
        let value: Value = serde_json::from_str(&devices.json().unwrap()).unwrap();
        assert_eq!(
            by_place(&value, "PCI 0000:03:00.0")["pcie_errors"],
            json!({"owner": "firmware", "corrected": 0, "nonfatal": 0, "fatal": 0, "failed": false})
        );
        assert!(!devices.text().contains("errors:"));
    }

    #[test]
    fn a_failed_device_says_so_with_no_error_files() {
        let machine = Machine::new("failed");
        machine.function("0000:03:00.0", 0x8086, 0x10d3, 0x020000);
        machine.put("pci/0000:03:00.0/error_state", "failed\n");
        let devices = gather(&machine.sources());
        let value: Value = serde_json::from_str(&devices.json().unwrap()).unwrap();
        assert_eq!(
            by_place(&value, "PCI 0000:03:00.0")["pcie_errors"],
            json!({"owner": null, "corrected": 0, "nonfatal": 0, "fatal": 0, "failed": true})
        );
        let text = devices.text();
        assert!(text.contains("; PCI 0000:03:00.0; FAILED\n"), "{text}");
        let failed = failed(&machine.sources());
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].address, "0000:03:00.0");
    }

    #[test]
    fn a_failed_bridge_is_not_folded_away() {
        let machine = Machine::new("bridge");
        machine.function("0000:00:1c.0", 0x8086, 0xa110, 0x060400);
        machine.function("0000:00:1d.0", 0x8086, 0xa110, 0x060400);
        machine.put("pci/0000:00:1c.0/error_state", "failed\n");
        machine.put("pci/0000:00:1d.0/error_state", "normal\n");
        let value = found(&machine);
        assert_eq!(by_place(&value, "PCI 0000:00:1c.0")["hidden"], json!(false));
        assert_eq!(by_place(&value, "PCI 0000:00:1d.0")["hidden"], json!(true));
    }

    #[test]
    fn a_machine_with_nothing_has_no_devices() {
        let machine = Machine::new("nothing");
        let devices = gather(&machine.sources());
        assert_eq!(
            serde_json::from_str::<Value>(&devices.json().unwrap()).unwrap(),
            json!({"format": 1, "devices": []})
        );
        assert_eq!(devices.text(), "The kernel found no device.\n");
    }

    #[test]
    fn a_network_card_has_its_driver_its_name_and_its_link() {
        let machine = Machine::new("network");
        machine.function("0000:03:00.0", 0x8086, 0x1533, 0x020000);
        machine.function("0000:04:00.0", 0x8086, 0x1533, 0x020000);
        machine.function("0000:05:00.0", 0x10ec, 0x8168, 0x020000);
        machine.card("net1", "radix-intel-net", "0000:03:00.0", "up");
        machine.card("net2", "radix-intel-net", "0000:04:00.0", "down");
        machine.bind("0000:03:00.0", "radix-intel-net");
        machine.bind("0000:04:00.0", "radix-intel-net");
        machine.put(
            "net/net2/card",
            "driver radix-intel-net\nbus 0000:04:00.0\nfastest 10000\nfirmware 9.53\n",
        );
        machine.put("pci/0000:03:00.0/numa_node", "1\n");
        machine.put("pci.ids", "8086  Intel Corporation\n\t1533  I210 Gigabit Network Connection\nC 02  Network controller\n\t00  Ethernet controller\n");
        let value = found(&machine);
        assert_eq!(
            by_place(&value, "PCI 0000:03:00.0"),
            &json!({
                "group": "network", "name": "Intel Corporation I210 Gigabit Network Connection",
                "ids": "8086:1533", "class": "Ethernet controller", "system": ["net1"],
                "driver": "radix-intel-net", "driver_told": true, "state": "working",
                "where": "PCI 0000:03:00.0", "place": null, "node": 1, "link": null,
                "firmware": null, "hidden": false,
            })
        );
        let second = by_place(&value, "PCI 0000:04:00.0");
        assert_eq!(
            (second["state"].clone(), second["firmware"].clone()),
            (json!("no-link"), json!("9.53"))
        );
        // A card with no driver link has none.
        let unknown = by_place(&value, "PCI 0000:05:00.0");
        assert_eq!(unknown["driver"], Value::Null);
        assert_eq!(unknown["driver_told"], json!(true));
        assert_eq!(unknown["state"], json!("no-driver"));
        assert_eq!(unknown["name"], json!("Device 10ec:8168"));
        assert_eq!(unknown["system"], json!([]));
    }

    #[test]
    fn the_driver_is_the_one_the_link_names_whatever_the_class() {
        let machine = Machine::new("storage");
        machine.function("0000:00:17.0", 0x8086, 0xa102, 0x010601);
        machine.bind("0000:00:17.0", "radix-ahci");
        machine.function("0000:01:00.0", 0x144d, 0xa808, 0x010802);
        machine.bind("0000:01:00.0", "radix-nvme");
        machine.function("0000:02:00.0", 0x1000, 0x0072, 0x010700);
        for disk in ["sda", "sdb", "nvme0n1"] {
            machine.disk(disk);
        }
        machine.put("block/sda1/partition", "1\n");
        machine.put("block/nvme0n1/device/firmware_rev", "1B2QEXM7\n");
        let value = found(&machine);
        let sata = by_place(&value, "PCI 0000:00:17.0");
        assert_eq!(sata["driver"], json!("radix-ahci"));
        assert_eq!(sata["system"], json!(["sda", "sdb"]));
        assert_eq!(
            (sata["state"].clone(), sata["group"].clone()),
            (json!("working"), json!("storage"))
        );
        let nvme = by_place(&value, "PCI 0000:01:00.0");
        assert_eq!(
            (nvme["driver"].clone(), nvme["system"].clone(), nvme["firmware"].clone()),
            (json!("radix-nvme"), json!(["nvme0n1"]), json!("1B2QEXM7"))
        );
        // No link: no kernel driver took it, which is told.
        let other = by_place(&value, "PCI 0000:02:00.0");
        assert_eq!(
            (other["driver"].clone(), other["driver_told"].clone()),
            (Value::Null, json!(true))
        );
    }

    #[test]
    fn disks_are_named_on_a_controller_only_where_the_names_leave_no_doubt() {
        // Two SATA controllers: which has sda is not told.
        let machine = Machine::new("two");
        machine.function("0000:00:17.0", 0x8086, 0xa102, 0x010601);
        machine.function("0000:05:00.0", 0x1b21, 0x0612, 0x010601);
        machine.bind("0000:00:17.0", "radix-ahci");
        machine.bind("0000:05:00.0", "radix-ahci");
        machine.disk("sda");
        let value = found(&machine);
        for place in ["PCI 0000:00:17.0", "PCI 0000:05:00.0"] {
            let controller = by_place(&value, place);
            assert_eq!(controller["driver"], json!("radix-ahci"));
            assert_eq!(
                (controller["system"].clone(), controller["state"].clone()),
                (json!([]), json!("working"))
            );
        }
        // One, but a USB stick is named `sd` too.
        let machine = Machine::new("stick");
        machine.function("0000:00:17.0", 0x8086, 0xa102, 0x010601);
        machine.bind("0000:00:17.0", "radix-ahci");
        machine.disk("sda");
        machine.disk("sdb");
        machine.usb_device("1-2", (0x0781, 0x5567), 0, "Cruzer Blade");
        machine.interface("1-2", 8, Some("usb-storage"));
        assert_eq!(by_place(&found(&machine), "PCI 0000:00:17.0")["system"], json!([]));
    }

    #[test]
    fn a_usb_controller_is_told_by_its_root_hubs() {
        let machine = Machine::new("controller");
        machine.function("0000:00:14.0", 0x8086, 0xa12f, 0x0c0330);
        machine.function("0000:00:1d.0", 0x8086, 0xa110, 0x060400);
        machine.root_hub(1, "xHCI Host Controller", "0000:00:14.0");
        machine.root_hub(2, "xHCI Host Controller", "0000:00:14.0");
        machine.bind("0000:00:14.0", "radix-xhci");
        let value = found(&machine);
        let controller = by_place(&value, "PCI 0000:00:14.0");
        assert_eq!(controller["group"], json!("usb"));
        assert_eq!(controller["driver"], json!("radix-xhci"));
        assert_eq!(controller["system"], json!(["usb1", "usb2"]));
        assert_eq!(controller["state"], json!("working"));
        // A bridge is hidden, with no driver.
        let bridge = by_place(&value, "PCI 0000:00:1d.0");
        assert_eq!((bridge["hidden"].clone(), bridge["state"].clone()), (json!(true), Value::Null));
    }

    #[test]
    fn a_failed_driver_says_why_and_the_firmwares_screen_is_basic() {
        let machine = Machine::new("bind-error");
        machine.function("0000:00:17.0", 0x8086, 0xa102, 0x010601);
        machine.function("0000:00:02.0", 0x8086, 0x1912, 0x030000);
        let why = "radix-ahci: it did not reset: 0x80";
        machine.put("pci/0000:00:17.0/bind_error", &format!("{why}\n"));
        machine.bind("0000:00:02.0", "simple-framebuffer");
        let value = found(&machine);
        let controller = by_place(&value, "PCI 0000:00:17.0");
        assert_eq!(controller["driver"], json!("radix-ahci"));
        assert_eq!(controller["state"], json!("failed"));
        assert_eq!(controller["error"], json!("it did not reset: 0x80"));
        let display = by_place(&value, "PCI 0000:00:02.0");
        assert_eq!(display["state"], json!("basic"));
        assert_eq!(display.get("error"), None);
        let text = gather(&machine.sources()).text();
        assert!(
            text.contains(": driver radix-ahci, failed (it did not reset: 0x80); PCI"),
            "{text}"
        );
    }

    /// An IOMMU, a chipset's timer, its counters and its instrumentation
    /// are none of the devices that miss a driver; its SD card reader is.
    #[test]
    fn a_function_that_needs_no_driver_has_no_state() {
        let machine = Machine::new("chipset");
        for (n, class) in [0x08_0600, 0x08_0200, 0x08_8000, 0x11_0100, 0x13_0000].iter().enumerate()
        {
            let address = format!("0000:00:{n:02x}.0");
            machine.function(&address, 0x1022, 0x1481, *class);
            let value = found(&machine);
            let device = by_place(&value, &format!("PCI {address}"));
            assert_eq!((&device["state"], &device["hidden"]), (&Value::Null, &json!(true)));
        }
        assert_eq!(gather(&machine.sources()).share_line(), None);
        machine.function("0000:01:00.0", 0x1022, 0x7906, 0x08_0501);
        // One that failed is not folded away, whatever it is.
        machine.function("0000:01:00.1", 0x1022, 0x1481, 0x08_0600);
        machine.put("pci/0000:01:00.1/bind_error", "radix-iommu: it did not start\n");
        let value = found(&machine);
        for (place, state) in [("PCI 0000:01:00.0", "no-driver"), ("PCI 0000:01:00.1", "failed")] {
            let device = by_place(&value, place);
            assert_eq!((&device["state"], &device["hidden"]), (&json!(state), &json!(false)));
        }
    }

    #[test]
    fn a_camera_whose_microphone_alone_has_a_driver_has_none() {
        let machine = Machine::new("camera");
        machine.usb_device("1-1", (0x046d, 0x0825), 0, "Webcam C270");
        for (name, class, driver) in [
            ("1-1:1.0", 0x0e, None),
            ("1-1:1.1", 0x0e, None),
            ("1-1:1.2", 0x01, Some("usb-audio")),
            ("1-1:1.3", 0x01, None),
        ] {
            machine.interface_as(name, class, driver);
        }
        // A keyboard whose extra keys nothing took works, as does one whose
        // interface is the maker's own.
        machine.usb_device("1-2", (0x046d, 0xc31c), 0, "Keyboard K120");
        machine.interface_as("1-2:1.0", 0x03, Some("usbhid"));
        machine.interface_as("1-2:1.1", 0x03, None);
        machine.interface_as("1-2:1.2", 0xff, None);
        let devices = gather(&machine.sources());
        let value: Value = serde_json::from_str(&devices.json().unwrap()).unwrap();
        assert_eq!(by_place(&value, "USB 1-1")["state"], json!("no-driver"));
        assert_eq!(by_place(&value, "USB 1-1")["driver"], json!("usb-audio"));
        assert_eq!(by_place(&value, "USB 1-2")["state"], json!("working"));
        let text = devices.text();
        assert!(text.contains(": driver usb-audio, none for the rest of it; USB 1-1\n"), "{text}");
        // A profile says that it has none.
        let drivers: Vec<_> = parts(&machine.sources()).into_iter().map(|p| p.driver).collect();
        assert_eq!(drivers, [None, Some("usbhid".to_string())]);
    }

    #[test]
    fn what_is_on_a_hub_that_can_be_unplugged_can_be_too() {
        let machine = Machine::new("unplugs");
        let removable = |name: &str, hub_ports: u8, says: &str| {
            machine.usb_device(name, (0x05e3, 0x0608), hub_ports, name);
            machine.put(&format!("usb/{name}/removable"), &format!("{says}\n"));
        };
        // The board's own hub, a dock, and a port that does not say.
        removable("1-1", 4, "fixed");
        removable("1-1.1", 0, "fixed");
        removable("1-1.2", 0, "removable");
        removable("1-1.3", 0, "unknown");
        removable("1-2", 4, "removable");
        removable("1-2.4", 4, "fixed");
        removable("1-2.4.1", 0, "unknown");
        removable("1-3", 4, "unknown");
        removable("1-3.1", 0, "fixed");
        // One that is on no hub the kernel lists.
        removable("2-1.1", 0, "fixed");
        let (_, usb) = lsusb::read_devices(&machine.sources().usb).unwrap();
        for (ports, unplugged) in [
            ((1, &[1][..]), Some(false)),
            ((1, &[1, 1]), Some(false)),
            ((1, &[1, 2]), Some(true)),
            ((1, &[1, 3]), None),
            ((1, &[2]), Some(true)),
            ((1, &[2, 4]), Some(true)),
            ((1, &[2, 4, 1]), Some(true)),
            ((1, &[3]), None),
            ((1, &[3, 1]), None),
            ((2, &[1, 1]), None),
        ] {
            let device = usb.iter().find(|d| (d.bus, d.ports.as_slice()) == ports).unwrap();
            assert_eq!(unplugs(device, &usb), unplugged, "{ports:?}");
        }
    }

    #[test]
    fn a_device_without_a_driver_is_followed_by_where_to_tell_of_it() {
        let machine = Machine::new("share");
        let line = |machine: &Machine| gather(&machine.sources()).share_line();
        machine.function("0000:00:1d.0", 0x8086, 0xa110, 0x060400);
        assert_eq!(line(&machine), None);
        machine.function("0000:05:00.0", 0x10ec, 0x8168, 0x020000);
        assert_eq!(
            line(&machine).unwrap(),
            "1 device has no driver. \"hardware share\" tells the Dukovo developers which one, \
             and shows every line first."
        );
        machine.usb_device("1-2", (0x1234, 0x0001), 0, "Strange Gadget");
        machine.interface("1-2", 0xff, None);
        assert_eq!(
            line(&machine).unwrap(),
            "2 devices have no driver. \"hardware share\" tells the Dukovo developers which \
             ones, and shows every line first."
        );
    }

    #[test]
    fn usb_devices_say_their_interfaces_drivers_and_none_where_none_took_them() {
        let machine = Machine::new("usb");
        machine.root_hub(1, "xHCI Host Controller", "0000:00:14.0");
        machine.usb_device("1-1", (0x046d, 0xc52b), 0, "USB Receiver");
        machine.interface("1-1", 3, Some("usbhid"));
        machine.usb_device("1-2", (0x1234, 0x0001), 0, "Strange Gadget");
        machine.interface("1-2", 0xff, None);
        machine.usb_device("1-3", (0x05e3, 0x0608), 4, "USB2.0 Hub");
        machine.interface("1-3", 9, Some("hub"));
        machine.put("usb.ids", "046d  Logitech, Inc.\n\tc52b  Unifying Receiver\nC 03  Human Interface Device\nC 09  Hub\n");
        let value = found(&machine);
        assert_eq!(
            by_place(&value, "USB 1-1"),
            &json!({
                "group": "usb", "name": "Logitech, Inc. Unifying Receiver", "ids": "046d:c52b",
                "class": "Human Interface Device", "system": [], "driver": "usbhid",
                "driver_told": true, "state": "working", "where": "USB 1-1", "place": null, "node": null,
                "link": null, "firmware": null, "hidden": false,
            })
        );
        // No driver link: the system knows none took it.
        let gadget = by_place(&value, "USB 1-2");
        assert_eq!(
            (gadget["driver"].clone(), gadget["driver_told"].clone()),
            (Value::Null, json!(true))
        );
        assert_eq!(gadget["state"], json!("no-driver"));
        assert_eq!(gadget["name"], json!("Strange Gadget"));
        // A hub is hidden; the root hub is not a row of its own.
        assert_eq!(by_place(&value, "USB 1-3")["hidden"], json!(true));
        assert_eq!(value["devices"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn the_text_groups_the_devices_and_counts_what_it_folds() {
        let machine = Machine::new("text");
        machine.function("0000:03:00.0", 0x8086, 0x1533, 0x020000);
        machine.function("0000:00:1d.0", 0x8086, 0xa110, 0x060400);
        machine.function("0000:00:02.0", 0x8086, 0x1912, 0x030000);
        machine.card("net1", "radix-intel-net", "0000:03:00.0", "down");
        machine.bind("0000:03:00.0", "radix-intel-net");
        let devices = gather(&machine.sources());
        let text = devices.text();
        assert!(text.starts_with("Network\n  Device 8086:1533 (8086:1533) as net1: driver radix-intel-net, no link; PCI 0000:03:00.0\n"), "{text}");
        assert!(
            text.contains(
                "\nDisplay\n  Device 8086:1912 (8086:1912): no driver; PCI 0000:00:02.0\n"
            ),
            "{text}"
        );
        assert!(
            text.ends_with(
                "\n1 bridges, hubs and parts of the chipset that work and need nothing are not \
                 listed.\n"
            ),
            "{text}"
        );
        assert_eq!(devices.devices.len(), 3);
    }
}
