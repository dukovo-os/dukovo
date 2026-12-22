// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine says for its hardware profile (ADR 0750), from the
//! readers the `hardware` commands have, so that a profile and `hardware
//! devices` never tell two stories.
//!
//! A machine's parts are listed by what they are and never by where: no
//! PCI address, USB port, slot or name of an interface is read into a
//! profile, the lists are sorted by the devices' numbers, and a part the
//! machine has several of is listed once. A USB disk is a device alone,
//! and what a card reader or an optical drive holds is no disk of the
//! machine. Devices for personal health (USB class 0x0F) are left out, as
//! one says something about a person's body.
//!
//! When a field of a profile is null where it should not be, the reader of
//! this file named for its section is where to look.

use radix_abi::errors::Kernel;

use super::private::Private;
use super::{
    BUILT_IN, Board, DEVICES_MAX, DISKS_MAX, Device, Disk, Facts, Firmware, Found, Listed,
    MONITORS_MAX, Machine, Memory, Monitor, PLUGGED_IN, Part, Processor, State, System, text,
};
use crate::admin_about::{self, dmi};
use crate::efiboot::{self, Variables};
use crate::hardware::devices::{self, Bus};
use crate::hardware::topology::Topology;
use crate::hardware::{screens, show};
use crate::hwinfo::{self, Tables};
use crate::lscpu::{self, Identity};
use crate::reports::facts;
use crate::{proc, raid};

const BLOCKS: &str = "/kernel/block";
const MICROCODE: &str = "/kernel/devices/system/cpu/cpu0/microcode/version";
const ACPI_TABLES: &str = "/kernel/firmware/acpi/tables";
/// The USB class of devices for personal health.
const HEALTH: u8 = 0x0f;

/// Where this machine is read from.
pub struct Sources<'a> {
    pub files: admin_about::Sources,
    pub processor: Identity,
    /// The firmware's tables, which take the platform capability.
    pub tables: Option<Tables>,
    pub variables: &'a dyn Variables,
}

/// Everything a profile of this machine can hold.
///
/// # Errors
///
/// When something its texts are held against cannot be read.
pub fn of_machine(first_share: bool) -> Result<Found, String> {
    let private = Private::of_machine().map_err(|what| {
        format!("No profile is drafted: its texts cannot be checked, as reportd cannot read {what}")
    })?;
    let release = facts::gather();
    let system = System {
        version: version_of(&release.version),
        channel: word(&release.channel, &["stable", "beta", "nightly"]),
        edition: release.edition.and_then(|edition| word(&edition, &["server", "desktop"])),
    };
    let sources = Sources {
        files: admin_about::Sources::machine(),
        processor: lscpu::identity(&lscpu::cpuid),
        tables: hwinfo::read_tables().ok(),
        variables: &efiboot::Firmware,
    };
    Ok(gather(&sources, system, first_share, &private))
}

/// The release that runs, as a profile names it.
pub fn version() -> String {
    version_of(&facts::gather().version)
}

/// The devices this machine has, as a profile lists them.
pub fn devices_now() -> Vec<Listed> {
    devices(&admin_about::Sources::machine()).0
}

/// Everything a profile of the machine at `sources` can hold, without what
/// `private` finds in it.
pub fn gather(
    sources: &Sources<'_>,
    system: System,
    first_share: bool,
    private: &Private,
) -> Found {
    let mut check = Check { private, matched: Vec::new() };
    let facts = Facts {
        machine: machine(sources, &mut check),
        board: Board {
            maker: check.text("board maker", dmi(&sources.files, "board_vendor")),
            name: check.text("board name", dmi(&sources.files, "board_name")),
        },
        firmware: firmware(sources, &mut check),
        processor: processor(sources, &mut check),
        memory: memory(sources),
    };
    let mut found = Found { system, first_share, facts, ..Found::default() };
    let (devices, health) = devices(&sources.files);
    found.health = health;
    let lists = [
        (devices, DEVICES_MAX),
        (disks(sources, &mut check), DISKS_MAX),
        (monitors(sources, &mut check), MONITORS_MAX),
    ];
    for (mut parts, most) in lists {
        let past = parts.len().saturating_sub(most);
        found.past_limits += u32::try_from(past).unwrap_or(u32::MAX);
        parts.truncate(most);
        found.parts.append(&mut parts);
    }
    found.matched = check.matched;
    found
}

/// The word of `words` that `said` is, in any case.
fn word(said: &str, words: &[&'static str]) -> Option<&'static str> {
    words.iter().find(|word| word.eq_ignore_ascii_case(said)).copied()
}

/// `version` if it is of the form the server takes, else this program's,
/// which is the release's own.
fn version_of(version: &str) -> String {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b".+-".contains(&b);
    let whole = version.len() <= 64
        && version.bytes().all(allowed)
        && version.starts_with(|c: char| c.is_ascii_digit());
    if whole { version.into() } else { env!("CARGO_PKG_VERSION").into() }
}

/// Holds each text of a profile against what is private here.
struct Check<'a> {
    private: &'a Private,
    /// What was left out for it, in the words the person is told.
    matched: Vec<&'static str>,
}

impl Check<'_> {
    /// `said` as a profile has it: none, and noted as `what`, when it has
    /// something private in it.
    fn text(&mut self, what: &'static str, said: Option<String>) -> Option<String> {
        let said = said?;
        // The whole of it, as a serial number may be past where it is cut.
        if self.private.is_in(&said) {
            if !self.matched.contains(&what) {
                self.matched.push(what);
            }
            return None;
        }
        text(&said)
    }
}

fn machine(sources: &Sources<'_>, check: &mut Check<'_>) -> Machine {
    let files = &sources.files;
    let chassis = dmi(files, "chassis_type").and_then(|kind| kind.parse().ok());
    Machine {
        maker: check.text("machine maker", dmi(files, "sys_vendor")),
        model: check.text("machine model", dmi(files, "product_name")),
        family: check.text("machine family", dmi(files, "product_family")),
        kind: chassis.and_then(kind_of_chassis),
        host: sources.processor.hypervisor.as_deref().map(host),
    }
}

/// The kind of machine a chassis of SMBIOS type `chassis` holds (DSP0134,
/// 7.4.1); none for type 2, which is "unknown".
fn kind_of_chassis(chassis: u8) -> Option<&'static str> {
    Some(match chassis {
        0 | 2 => return None,
        3..=7 | 13 | 15 | 16 | 24 => "desktop",
        8..=10 | 14 | 31 | 32 => "laptop",
        35 | 36 => "mini",
        17 | 23 | 25 | 28 | 29 => "server",
        11 | 30 => "tablet",
        _ => "other",
    })
}

/// The word for what calls itself `hypervisor`, as [`lscpu`] names it.
fn host(hypervisor: &str) -> &'static str {
    match hypervisor {
        // QEMU without KVM is the same host with a slower processor.
        "KVM" | "TCG" => "kvm",
        "VMware" => "vmware",
        "Microsoft" => "hyper-v",
        "Xen" => "xen",
        "VBoxVBoxVBox" => "virtualbox",
        _ => "other",
    }
}

fn firmware(sources: &Sources<'_>, check: &mut Check<'_>) -> Firmware {
    let files = &sources.files;
    // Firmware that starts by UEFI and has no Secure Boot has no variable
    // of it; one that starts by BIOS has no variables at all.
    let (boot, secure_boot) = match sources.variables.get("SecureBoot") {
        Ok(value) => (Some("uefi"), Some(value.is_some_and(|value| value.first() == Some(&1)))),
        Err(why) if why == Kernel::NotSupported.status(0) => (Some("bios"), Some(false)),
        Err(_) => (None, None),
    };
    let has = |table: &str| files.at(ACPI_TABLES).join(table).exists();
    Firmware {
        maker: check.text("firmware maker", dmi(files, "bios_vendor")),
        version: check.text("firmware version", dmi(files, "bios_version")),
        // `07/12/2023`: the year alone.
        year: dmi(files, "bios_date")
            .and_then(|date| date.rsplit('/').next()?.parse().ok())
            .filter(|year| (1980..=2100).contains(year)),
        boot,
        secure_boot,
        tpm: match (has("TPM2"), has("TCPA")) {
            (true, _) => Some("2.0"),
            (false, true) => Some("1.2"),
            (false, false) => None,
        },
    }
}

fn processor(sources: &Sources<'_>, check: &mut Check<'_>) -> Processor {
    let said = &sources.processor;
    let topology = Topology::read(&sources.files.at("/kernel"));
    let packages = topology.packages.len();
    let sockets = if packages > 0 {
        packages
    } else {
        sources.tables.as_ref().and_then(show::sockets).unwrap_or(1) as usize
    };
    let threads: usize = topology.packages.iter().map(|package| package.cpus.len()).sum();
    let threads = if threads > 0 {
        threads
    } else {
        let kernels = sources.files.read("/kernel/cpus");
        kernels.and_then(|text| text.trim().parse().ok()).unwrap_or(1)
    };
    let cores: usize = topology.packages.iter().map(|package| package.cores).sum();
    let cores =
        if cores > 0 { cores } else { threads.div_ceil(said.threads_per_core.max(1) as usize) };
    let count = |number: usize| u16::try_from(number).unwrap_or(u16::MAX).max(1);
    Processor {
        vendor: check.text("processor vendor", Some(said.vendor.clone())),
        family: u16::try_from(said.family).ok(),
        model: u16::try_from(said.model).ok(),
        stepping: u16::try_from(said.stepping).ok(),
        microcode: sources.files.read(MICROCODE).and_then(|text| microcode(&text)),
        name: check.text("processor name", said.name.clone()),
        sockets: count(sockets),
        cores: count(cores),
        threads: count(threads),
        hybrid: said.hybrid,
    }
}

/// A microcode revision as `0x` and its digits; none for 0, which is a
/// processor without an update.
fn microcode(text: &str) -> Option<String> {
    let revision = u32::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()?;
    (revision != 0).then(|| format!("{revision:#x}"))
}

fn memory(sources: &Sources<'_>) -> Memory {
    const GIB: u64 = 1 << 30;
    let installed = sources.tables.as_ref().and_then(show::installed);
    let modules: Vec<&show::Module> = installed
        .iter()
        .flat_map(|installed| &installed.modules)
        .filter(|module| !STORES.contains(&module.kind.as_str()))
        .collect();
    // The modules' own sizes, as the kernel counts what the firmware left
    // it; that count where the tables do not say.
    let sizes: Option<u64> = modules.iter().map(|module| module.bytes).sum();
    let counted = || {
        let text = sources.files.read(format!("{}/meminfo", proc::PROC)).unwrap_or_default();
        proc::parse_memory(text.as_bytes()).total * 1024
    };
    let bytes = sizes.filter(|&bytes| bytes > 0).unwrap_or_else(counted);
    Memory {
        gib: u32::try_from((bytes + GIB / 2) / GIB).unwrap_or(u32::MAX).min(1 << 20),
        kind: modules.first().map(|module| memory_kind(&module.kind)),
        // The slowest module's, which all of them run at.
        speed: modules
            .iter()
            .filter_map(|module| u16::try_from(module.speed?).ok())
            .filter(|&speed| speed > 0)
            .min(),
        modules: u16::try_from(modules.len()).ok().filter(|n| (1..=1024).contains(n)),
        ecc: installed.as_ref().and_then(|installed| installed.ecc),
    }
}

/// The kinds SMBIOS lists with the memory that are none a program runs in:
/// the firmware's own chip, and storage in a memory slot.
const STORES: [&str; 6] =
    ["ROM", "Flash", "EEPROM", "FEPROM", "EPROM", "Logical non-volatile device"];

/// The form's word for a kind of memory as SMBIOS names it.
fn memory_kind(kind: &str) -> &'static str {
    const WORDS: [&str; 8] = ["DDR", "DDR2", "DDR3", "DDR4", "DDR5", "LPDDR3", "LPDDR4", "LPDDR5"];
    match kind {
        "DDR2 FB-DIMM" => "DDR2",
        _ => word(kind, &WORDS).unwrap_or("other"),
    }
}

/// The devices, sorted, and how many for personal health were left out.
fn devices(files: &admin_about::Sources) -> (Vec<Listed>, u32) {
    let mut health = 0;
    let mut listed = Vec::new();
    for part in devices::parts(&devices::Sources::of(files)) {
        let id = format!("{:04x}:{:04x}", part.vendor, part.device);
        let driver = part.driver.as_deref().and_then(driver);
        let state = state(part.state);
        let device = match part.bus {
            Bus::Pci { subsystem, class: (class, subclass) } => Device::Pci {
                id,
                subsystem: subsystem.map(|(vendor, device)| format!("{vendor:04x}:{device:04x}")),
                class: format!("{class:02x}{subclass:02x}"),
                driver,
                state,
                marked: None,
            },
            Bus::Usb { classes, .. } if classes.contains(&HEALTH) => {
                health += 1;
                continue;
            }
            Bus::Usb { classes, removable } => Device::Usb {
                id,
                class: format!("{:02x}", classes.first().copied().unwrap_or(0)),
                place: removable.map(|yes| if yes { PLUGGED_IN } else { BUILT_IN }),
                driver,
                state,
                marked: None,
            },
        };
        listed.push(Listed {
            part: Part::Device(device),
            name: part.name,
            class: part.class,
            error: part.error,
            count: 1,
        });
    }
    (once_each(listed), health)
}

fn state(state: Option<devices::State>) -> State {
    match state {
        // A card with no cable in it works.
        Some(devices::State::Working | devices::State::NoLink) => State::Working,
        Some(devices::State::NoDriver) => State::NoDriver,
        Some(devices::State::Failed) => State::Failed,
        Some(devices::State::Basic) => State::Basic,
        None => State::NotTold,
    }
}

/// A driver's name as the server takes one, 1 to 32 of `a-z0-9_-`: every
/// driver of Dukovo has such a name.
fn driver(name: &str) -> Option<String> {
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b);
    ((1..=32).contains(&name.len()) && name.bytes().all(allowed)).then(|| name.to_string())
}

/// The machine's own disks: those the kernel names, and those a RAID
/// controller has in place of what it shows of them, its volumes.
fn disks(sources: &Sources<'_>, check: &mut Check<'_>) -> Vec<Listed> {
    let controllers = raid::read(&sources.files.at(raid::ROOT));
    let members: Vec<&raid::Disk> = controllers.iter().flat_map(|c| &c.disks).collect();
    let mut listed = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(sources.files.at(BLOCKS))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        let read = |file: &str| {
            let text = sources.files.read(format!("{BLOCKS}/{name}/{file}"))?;
            Some(text.trim().to_string()).filter(|text| !text.is_empty())
        };
        // A partition, an unlocked volume and a floppy disk have no
        // transport.
        let Some(transport) = read("transport") else { continue };
        let bus = match transport.as_str() {
            "usb" => continue,
            "raid" if !members.is_empty() => continue,
            "nvme" => "nvme",
            "sata" => "sata",
            "virtio" => "virtio",
            "mmc" => "mmc",
            "raid" => "raid",
            _ => "other",
        };
        if read("removable").as_deref() == Some("1") {
            continue;
        }
        let bytes = read("size").and_then(|blocks| blocks.parse::<u64>().ok()).unwrap_or(0) * 512;
        let disk = Disk {
            bus,
            model: check.text("disk model", read("device/model")),
            firmware: check.text("disk firmware", read("device/firmware_rev")),
            gb: gigabytes(bytes),
            solid_state: match read("queue/rotational").as_deref() {
                Some("0") => Some(true),
                Some("1") => Some(false),
                _ => None,
            },
        };
        listed.push(disk_listed(disk));
    }
    for member in members {
        // A SATA disk's vendor is `ATA`, which is none.
        let vendor = member.vendor.as_deref().filter(|&vendor| vendor != "ATA");
        let parts: Vec<&str> = vendor.into_iter().chain(member.model.as_deref()).collect();
        let disk = Disk {
            bus: member
                .interface
                .as_deref()
                .and_then(|interface| word(interface, &["sas", "sata", "nvme"]))
                .unwrap_or("other"),
            model: check.text("disk model", Some(parts.join(" "))),
            firmware: check.text("disk firmware", member.revision.clone()),
            gb: gigabytes(member.raw_size.or(member.size).unwrap_or(0)),
            solid_state: match member.media.as_deref() {
                Some("ssd") => Some(true),
                Some("hdd") => Some(false),
                _ => None,
            },
        };
        listed.push(disk_listed(disk));
    }
    once_each(listed)
}

/// `bytes` in whole GB, as a disk's label says them.
fn gigabytes(bytes: u64) -> u32 {
    const GB: u64 = 1_000_000_000;
    u32::try_from((bytes + GB / 2) / GB).unwrap_or(u32::MAX).min(1 << 20)
}

fn disk_listed(disk: Disk) -> Listed {
    let name = match &disk.model {
        Some(model) => format!("{model}, {} GB", disk.gb),
        None => format!("a disk of {} GB", disk.gb),
    };
    Listed { part: Part::Disk(disk), name, class: None, error: None, count: 1 }
}

fn monitors(sources: &Sources<'_>, check: &mut Check<'_>) -> Vec<Listed> {
    let state = sources.files.read(screens::STATE).unwrap_or_default();
    let size = |pixels: u32| u16::try_from(pixels).ok().filter(|&pixels| pixels > 0);
    let mut listed = Vec::new();
    for said in screens::monitors(&state) {
        let (Some(width), Some(height)) = (size(said.width), size(said.height)) else { continue };
        let maker =
            |maker: &String| maker.len() == 3 && maker.bytes().all(|b| b.is_ascii_uppercase());
        let monitor = Monitor {
            maker: said.maker.filter(maker),
            product: said
                .product
                .filter(|&product| product <= 0xffff)
                .map(|product| format!("{product:04x}")),
            name: check.text("monitor name", said.name),
            width,
            height,
            hz: u16::try_from((said.refresh_mhz + 500) / 1000)
                .ok()
                .filter(|hz| (1..=1000).contains(hz)),
        };
        let name = match &monitor.name {
            Some(name) => format!("{name}, {width} by {height}"),
            None => format!("a monitor of {width} by {height}"),
        };
        listed.push(Listed {
            part: Part::Monitor(monitor),
            name,
            class: None,
            error: None,
            count: 1,
        });
    }
    once_each(listed)
}

/// `parts` sorted, each kind of part once with how many there are.
fn once_each(mut parts: Vec<Listed>) -> Vec<Listed> {
    parts.sort_by(|a, b| a.part.cmp(&b.part));
    let mut once: Vec<Listed> = Vec::with_capacity(parts.len());
    for part in parts {
        match once.last_mut() {
            Some(last) if last.part == part.part => last.count += 1,
            _ => once.push(part),
        }
    }
    once
}

#[cfg(test)]
mod tests;
