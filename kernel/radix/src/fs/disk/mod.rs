// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Disks: PCI discovery, and the drivers of the disks found.
//!
//! [`init`] walks every PCI segment the firmware describes (`radix_hw::pci`),
//! logs each function it finds, and binds the disks' controllers: virtio
//! block devices ([`virtio`], named `vda`, `vdb` and on), AHCI controllers
//! ([`ahci`], whose disks are named `sda`, `sdb` and on), IDE controllers
//! and SATA controllers in IDE mode ([`ide`], whose disks are named the
//! same way), NVMe
//! controllers ([`nvme`], whose namespaces are named `nvme0n1` and on),
//! SD card readers ([`sdhci`], whose cards are named `mmcblk0` and on),
//! Intel VMDs ([`vmd`], the NVMe controllers behind which are walked as
//! a PCI segment of their own and named as the others are), MegaRAID
//! RAID controllers ([`megaraid`], whose volumes and pass-through disks
//! are named `sda` and on),
//! and xHCI controllers (`crate::usb`), whose sticks and USB disks
//! ([`usb`]) are named `sda` and on too: each `sd` disk takes the first
//! letter free, as on Linux, the SATA disks found at boot first, and a
//! USB disk's goes back when it is unplugged. A
//! disk's partitions are named after it (`vda1`, `sda2`, and with a `p`
//! after a name that ends in a digit, `nvme0n1p1`, `mmcblk0p1`), read from its MBR or
//! GPT (`radix_block::partition`); every one appears in `/devices` and
//! `/kernel/block`, and leaves them with its disk ([`unregister`]).
//! A drive whose medium comes and goes ([`removable`], ADR 0430) keeps
//! its name while it is empty; each medium put in it takes the place of
//! the one before ([`replace`]), with its own partitions.
//! Requests to every disk go through the same queue
//! ([`queue`]), whatever drives it. Before the machine is powered off,
//! [`shutdown`] empties every disk's write cache and shuts the NVMe and
//! RAID controllers down.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::block as request;
use radix_abi::errors::{File as FileError, Kernel};
use radix_block::{DeviceRef, Health, Info, SelfTest, partition};
use radix_hal::{Devices, PciSegment, UserMode};
use radix_hw::Mmio;
use radix_hw::pci::{self, Address, Function};
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{Mutex, SpinLock};
use radix_virtio::device_type;

pub use self::failures::{Failure, failure, set_failure};
pub use self::floppy::find as find_floppy_drives;
pub use self::queue::{handed_back, in_hand};
use self::removable::Drive;
use crate::Arch;

pub mod account;
pub mod ahci;
pub mod bay;
mod failures;
mod floppy;
mod handed;
mod ide;
pub mod megaraid;
pub mod nvme;
mod optical;
mod optical_port;
mod pvscsi;
mod queue;
pub mod removable;
mod scsi_health;
mod sdhci;
mod selftest;
pub mod storvsc;
pub mod usb;
mod virtio;
mod virtio_scsi;
mod vmd;

/// A disk's name: `vda`, `vda1`, `nvme0n1p12-unlocked`.
pub type Name = TextBuf<24>;

/// What follows the name of a device whose BitLocker volume is unlocked
/// in the name of the volume unlocked (ADR 0240).
const UNLOCKED: &str = "-unlocked";

/// What every disk has done since boot, for `/processes/stat` and vmstat(8):
/// the reads and writes finished, and the 512-byte sectors they moved.
pub static READS: AtomicU64 = AtomicU64::new(0);
pub static READ_SECTORS: AtomicU64 = AtomicU64::new(0);
pub static WRITES: AtomicU64 = AtomicU64::new(0);
pub static WRITTEN_SECTORS: AtomicU64 = AtomicU64::new(0);

/// What the PCI scan found: where each function is, its vendor and
/// device IDs, its class code, revision and subsystem, for
/// `/kernel/bus/pci`.
#[derive(Clone, Debug)]
pub struct PciFunction {
    /// Where it is.
    pub address: Address,
    /// Its vendor ID.
    pub vendor: u16,
    /// Its device ID.
    pub device: u16,
    /// Its class, subclass and programming interface.
    pub class: u32,
    /// Its revision.
    pub revision: u8,
    /// Its subsystem vendor and subsystem IDs, (0, 0) for none.
    pub subsystem: (u16, u16),
    /// The segment and root bus whose NUMA node it has ([`numa_node`]):
    /// where the scan found it, or for a function behind an Intel VMD,
    /// where the VMD itself is, since the VMD's domain sits on the
    /// socket the VMD does.
    pub numa_root: (u16, u8),
    /// The driver that took it, by its crate's name; `None` for one none
    /// has ([`set_driver`]).
    pub driver: Option<&'static str>,
    /// Its configuration space, which stays mapped.
    config: Mmio,
}

impl PciFunction {
    /// The function's registers as they are now; `None` if it no longer
    /// answers.
    pub fn now(&self) -> Option<Function> {
        Function::attach(self.address, self.config.clone())
    }
}

/// The `sd` letters taken, a bit each from `sda`'s: SATA and USB disks
/// share them.
static SD_LETTERS: AtomicU32 = AtomicU32::new(0);
/// The warning that [`FUNCTIONS`] is full has been logged.
static FULL_WARNED: AtomicBool = AtomicBool::new(false);
/// The PCI scan is done: the SATA disks it found have their names.
static SCANNED: AtomicBool = AtomicBool::new(false);

/// Takes the first `sd` letter free; returns it and the disk's name, or
/// `None` once all 26 are taken.
fn take_sd_name() -> Option<(u32, Name)> {
    let mut taken = SD_LETTERS.load(Ordering::Acquire);
    loop {
        let letter = (!taken).trailing_zeros();
        if letter >= 26 {
            return None;
        }
        match SD_LETTERS.compare_exchange_weak(
            taken,
            taken | 1 << letter,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                let mut name = Name::new();
                let _ = write!(name, "sd{}", (b'a' + letter as u8) as char);
                return Some((letter, name));
            }
            Err(now) => taken = now,
        }
    }
}

/// Gives back an `sd` letter [`take_sd_name`] took.
fn give_back_sd_letter(letter: u32) {
    SD_LETTERS.fetch_and(!(1 << letter), Ordering::AcqRel);
}

/// Waits until the PCI scan is done, so that the disks it found are named
/// before one that comes after: a USB disk's thread, before it takes a
/// name.
fn wait_for_scan() {
    while !SCANNED.load(Ordering::Acquire) {
        crate::sched::sleep_ns(10_000_000);
    }
}

/// The class and subclass of a PCI-to-PCI bridge.
const PCI_BRIDGE: u32 = 0x0604;

/// The most functions [`pci_functions`] lists. A server's uncore alone
/// has more than 128.
const MAX_FUNCTIONS: usize = 1024;

/// The functions, and how many places from the first may hold one.
static FUNCTIONS: SpinLock<([Option<PciFunction>; MAX_FUNCTIONS], usize)> =
    SpinLock::new(([const { None }; MAX_FUNCTIONS], 0));

/// The most root buses [`ROOTS`] and [`ROOT_NODES`] hold: a two-socket
/// Xeon Scalable has about a dozen, an eight-socket machine about fifty.
const MAX_ROOTS: usize = 64;

/// The root buses the scan found, as (segment, root bus).
static ROOTS: SpinLock<[Option<(u16, u8)>; MAX_ROOTS]> = SpinLock::new([None; MAX_ROOTS]);

/// The NUMA node of each root bus the firmware named one for, as
/// (segment, root bus, node).
static ROOT_NODES: SpinLock<[Option<(u16, u8, u8)>; MAX_ROOTS]> = SpinLock::new([None; MAX_ROOTS]);

/// Calls `f` with every PCI function there is: those the scan found, in
/// order, and those of cards put in since ([`add_function`]).
pub fn pci_functions(mut f: impl FnMut(&PciFunction)) {
    // One at a time, and without the lock held while `f` runs: a copy of
    // the whole table would not fit a kernel stack. A card taken out
    // leaves its places empty for the next one.
    for index in 0..MAX_FUNCTIONS {
        let function = {
            let functions = FUNCTIONS.lock();
            if index >= functions.1 {
                break;
            }
            functions.0[index].clone()
        };
        if let Some(function) = function {
            f(&function);
        }
    }
}

/// Lists `function`, of a card put in while the machine runs, whose NUMA
/// node is that of `numa_root`'s ([`PciFunction::numa_root`]), and logs it.
pub fn add_function(function: &Function, numa_root: (u16, u8)) {
    describe(function, numa_root);
}

/// Takes the function at `address` off the list: its card was taken out.
pub fn remove_function(address: Address) {
    failures::forget(address);
    let mut functions = FUNCTIONS.lock();
    let mut listed = functions.0.iter_mut();
    if let Some(gone) =
        listed.find(|kept| kept.as_ref().is_some_and(|function| function.address == address))
    {
        *gone = None;
    }
}

/// Why a driver keeps a device it was asked to let go of.
#[derive(Clone, Debug)]
pub enum Kept {
    /// This disk of it is in use.
    InUse(Name),
    /// This driver cannot let go of a device while the machine runs.
    Driver(&'static str),
}

/// The driver that has the function at `address`.
fn driver_of(address: Address) -> Option<&'static str> {
    let functions = FUNCTIONS.lock();
    functions.0.iter().flatten().find(|function| function.address == address)?.driver
}

/// Gives `function`, of a card put in while the machine runs, to its
/// driver. Only NVMe controllers have one that takes a device after the
/// machine started; returns whether it did.
pub fn bind_added(function: &Function) -> bool {
    if function.class() != radix_nvme::PCI_CLASS {
        return false;
    }
    let mut count = 0;
    nvme::bind(function, &mut count);
    count > 0
}

/// Whether the function at `address` can be set up again after a reset:
/// its driver is an NVMe controller's, or it has none.
pub fn revives(address: Address) -> bool {
    driver_of(address).is_none_or(|driver| driver == nvme::DRIVER)
}

/// The driver that keeps the function at `address` for good, if one does. A
/// PCI-to-PCI bridge is kept with or without a driver: what comes in its
/// place would need bus numbers of its own.
fn keeper_of(address: Address) -> Option<&'static str> {
    let functions = FUNCTIONS.lock();
    let mut listed = functions.0.iter().flatten();
    let function = listed.find(|function| function.address == address)?;
    match function.driver {
        Some(nvme::DRIVER) => None,
        None if function.class >> 8 == PCI_BRIDGE => Some(crate::pcie::DRIVER),
        driver => driver,
    }
}

/// Whether the function at `address` can leave while the machine runs: its
/// driver lets go of it, or it has none.
pub fn leaves(address: Address) -> bool {
    keeper_of(address).is_none()
}

/// Has the drivers of a card's functions, at `addresses`, let go of them,
/// so that the card can be taken out.
///
/// # Errors
///
/// Why one of them is kept; nothing has changed then for any.
pub fn let_go(addresses: &[Address]) -> Result<(), Kept> {
    if let Some(driver) = addresses.iter().find_map(|&address| keeper_of(address)) {
        return Err(Kept::Driver(driver));
    }
    withdraw(|| addresses.iter().flat_map(|&address| nvme::disks_at(address)))?;
    addresses.iter().for_each(|&address| nvme::let_go(address));
    Ok(())
}

/// Takes the disks `names` gives out of `/devices`, so that nothing opens
/// them anew, and empties their write caches: they are let go of next. The
/// kernel's list keeps them, by which a mount of theirs is known.
///
/// # Errors
///
/// The disk in use; all are in `/devices` then.
fn withdraw<I: Iterator<Item = Name>>(names: impl Fn() -> I) -> Result<(), Kept> {
    let used =
        || names().find(|name| in_use(name.as_str())).map_or(Ok(()), |name| Err(Kept::InUse(name)));
    used()?;
    for (part, _) in names().flat_map(|name| parts_of(name.as_str())) {
        super::devfs::remove_block(part.as_str());
    }
    names().for_each(|name| flush(name.as_str()));
    // One may have been mounted before it was out of reach.
    used().inspect_err(|_| {
        for (part, device) in names().flat_map(|name| parts_of(name.as_str())) {
            super::devfs::add_block(part.as_str(), device);
        }
    })
}

/// The function at `address` is gone: its driver gives up on it.
pub fn give_up(address: Address) {
    if driver_of(address) == Some(nvme::DRIVER) {
        nvme::give_up(address);
    }
}

/// Has the driver of `function` set it up again after a reset, once its
/// configuration is written back; returns whether it runs.
pub fn revive(function: &Function) -> bool {
    match driver_of(function.address()) {
        None => true,
        Some(nvme::DRIVER) => nvme::revive(function),
        Some(_) => false,
    }
}

/// Records that `driver`, a driver crate's name, took the function at
/// `address` (ADR 0668). One the scan did not list, as Hyper-V's, is left
/// out.
pub fn set_driver(address: Address, driver: &'static str) {
    let mut functions = FUNCTIONS.lock();
    let mut found = functions.0.iter_mut().flatten();
    if let Some(function) = found.find(|function| function.address == address) {
        function.driver = Some(driver);
    }
}

/// Calls `f` with the segment and number of every root bus the scan
/// found a function on, in the order found.
pub fn pci_roots(mut f: impl FnMut(u16, u8)) {
    for index in 0..MAX_ROOTS {
        let Some((segment, root)) = ROOTS.lock()[index] else { break };
        f(segment, root);
    }
}

/// Whether the scan found functions on root bus `root` of `segment`.
pub fn has_pci_root(segment: u16, root: u8) -> bool {
    ROOTS.lock().iter().flatten().any(|&found| found == (segment, root))
}

/// Records that the scan found functions on root bus `root` of `segment`.
fn remember_root(segment: u16, root: u8) {
    let mut roots = ROOTS.lock();
    if let Some(free) = roots.iter_mut().find(|entry| entry.is_none()) {
        *free = Some((segment, root));
    }
}

/// Gives root bus `root` of `segment` the NUMA node `node`, from the
/// proximity domain of the ACPI host bridge that names it. Called from a
/// thread that may sleep, after uACPI starts.
pub fn set_numa_node(segment: u16, root: u8, node: u8) {
    let full = {
        let mut nodes = ROOT_NODES.lock();
        let slot =
            nodes.iter_mut().find(|entry| entry.is_none_or(|(s, r, _)| (s, r) == (segment, root)));
        match slot {
            Some(slot) => {
                *slot = Some((segment, root, node));
                false
            }
            None => true,
        }
    };
    if full {
        warn!("PCI: no room for the node of root bus {segment:04x}:{root:02x}");
    }
}

/// The NUMA node of `function`, as its root bus's ACPI host bridge gave
/// it; `None` when the firmware named none, or uACPI has not run.
pub fn numa_node(function: &PciFunction) -> Option<u8> {
    let (segment, root) = function.numa_root;
    ROOT_NODES.lock().iter().flatten().find(|(s, r, _)| (*s, *r) == (segment, root)).map(|e| e.2)
}

/// Where a partition is on its disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its number in the disk's table, as in its name.
    pub number: u32,
    /// Its first sector on the disk.
    pub first: u64,
    /// What kind its table says it is.
    pub kind: partition::Kind,
    /// What tells it apart from every other, as Linux's PARTUUID.
    pub unique: partition::Unique,
}

/// What a disk says it is, as its controller identifies it: text padded
/// with spaces or NULs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ident {
    /// Its model.
    pub model: [u8; 40],
    /// Its serial number: a SATA, NVMe or virtio disk's 20 bytes, or a
    /// USB device's string, up to [`SERIAL`] bytes of it.
    pub serial: [u8; SERIAL],
    /// Its firmware's revision.
    pub firmware: [u8; 8],
}

impl Ident {
    /// Its model, without the padding.
    pub fn model(&self) -> &str {
        unpadded(&self.model)
    }

    /// Its serial number, without the padding.
    pub fn serial(&self) -> &str {
        unpadded(&self.serial)
    }

    /// Its firmware's revision, without the padding.
    pub fn firmware(&self) -> &str {
        unpadded(&self.firmware)
    }
}

/// The most bytes of a disk's serial number kept: more than any USB
/// stick's has been seen to use.
pub const SERIAL: usize = 64;

/// `text`, padded with spaces to `N` bytes, or cut to them.
pub fn padded<const N: usize>(text: &[u8]) -> [u8; N] {
    let mut out = [b' '; N];
    let n = text.len().min(N);
    out[..n].copy_from_slice(&text[..n]);
    out
}

/// Text a disk gave, without the spaces and NULs around it; empty if it
/// is not UTF-8.
fn unpadded(text: &[u8]) -> &str {
    core::str::from_utf8(text).unwrap_or("").trim_matches(|c: char| c == ' ' || c == '\0')
}

/// A disk or partition the kernel has.
pub struct Entry {
    /// Its name, as in `/devices`.
    pub name: Name,
    pub device: DeviceRef,
    /// For a partition, where it is on its disk.
    pub place: Option<Place>,
    /// For a disk, how it is attached, as lsblk's TRAN names it (`sata`,
    /// `nvme`, `usb`); `raid` for a volume of a RAID controller.
    pub transport: Option<&'static str>,
    /// For a disk that says, what it is.
    pub ident: Option<Ident>,
}

/// A disk or partition in the kernel's list.
struct Listed {
    entry: Entry,
    /// Its number, higher than that of each one listed before it.
    sequence: u64,
}

impl Listed {
    fn new(entry: Entry) -> Listed {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Listed { entry, sequence: LAST.fetch_add(1, Ordering::Relaxed) + 1 }
    }
}

/// Every disk and partition, in the order they were found.
static DISKS: Mutex<Option<alloc::vec::Vec<Listed, Kmalloc>>> = Mutex::new(None);

/// Finds and sets up the disks.
pub fn init() {
    let mut segments = [None; 8];
    let mut count = 0;
    <Arch as Devices>::pci_segments(&mut |segment| {
        if count < segments.len() {
            segments[count] = Some(segment);
            count += 1;
        }
    });
    if count == 0 {
        info!("PCI: the firmware describes no PCI Express configuration space; no disks");
        SCANNED.store(true, Ordering::Release);
        return;
    }
    let mut functions = 0;
    let mut disks = 0;
    let mut sata = 0;
    let mut optical = 0;
    let mut ide = 0;
    let mut cards = 0;
    let mut controllers = 0;
    let (mut adapters, mut scsi, mut vmware, mut raids) = (0, 0, 0, 0);
    for segment in segments.iter().flatten() {
        let PciSegment { base, segment: number, first_bus, last_bus } = *segment;
        let mut map_bus = |bus: u8| {
            let phys = base + (u64::from(bus) << 20);
            <Arch as Devices>::map_device(phys, pci::BUS_SIZE)
        };
        let mut answers =
            |bus: u8| <Arch as Devices>::pci_bus_answers(base + (u64::from(bus) << 20));
        let mut on_root = [0u16; 256];
        pci::scan(
            number,
            first_bus,
            last_bus,
            &mut map_bus,
            &mut answers,
            &mut |function, root| {
                functions += 1;
                on_root[usize::from(root)] = on_root[usize::from(root)].saturating_add(1);
                describe(&function, (number, root));
                if device_type(&function) == Some(radix_virtio::device_type::BLOCK) {
                    let set_up = virtio::bind(&function, disks);
                    disks += usize::from(set_up.is_ok());
                    bound(&function, "radix-virtio", "virtio block device", set_up);
                } else if device_type(&function) == Some(radix_virtio::device_type::SCSI) {
                    let set_up = virtio_scsi::bind(&function, adapters, &mut scsi);
                    bound(&function, "radix-virtio", "virtio SCSI adapter", set_up);
                    adapters += 1;
                } else if (function.vendor_id(), function.device_id())
                    == (radix_pvscsi::VENDOR, radix_pvscsi::DEVICE)
                {
                    let set_up = pvscsi::bind(&function, vmware, &mut scsi);
                    bound(&function, "radix-pvscsi", "VMware PVSCSI adapter", set_up);
                    vmware += 1;
                } else if function.vendor_id() == radix_megaraid::VENDOR
                    && radix_megaraid::Family::of(function.device_id()).is_some()
                {
                    let set_up = megaraid::bind(&function, raids, &mut scsi);
                    bound(&function, "radix-megaraid", "MegaRAID controller", set_up);
                    raids += 1;
                } else if device_type(&function) == Some(radix_virtio::device_type::CONSOLE) {
                    crate::vports::bind(&function);
                } else if device_type(&function) == Some(radix_virtio::device_type::NET) {
                    crate::net::bind(&function);
                } else if device_type(&function) == Some(radix_virtio::device_type::SOUND) {
                    crate::audio::virtio::bind(&function);
                } else if device_type(&function) == Some(radix_virtio::device_type::GPU) {
                    crate::display::virtio::bind(&function);
                } else if device_type(&function) == Some(radix_virtio::device_type::INPUT) {
                    crate::input::virtio::bind(&function);
                } else if radix_hda::is_hda(&function) {
                    crate::audio::hda::bind(&function);
                } else if vmd::is_vmd(&function) {
                    vmd::bind(&function, root, &mut controllers, &mut functions);
                } else if function.class() == radix_ahci::PCI_CLASS {
                    let set_up = ahci::bind(&function, (&mut sata, &mut optical));
                    bound(&function, "radix-ahci", "AHCI controller", set_up);
                } else if is_ide(&function) {
                    let set_up = ide::bind(&function, (&mut ide, &mut optical));
                    bound(&function, "radix-ide", "IDE controller", set_up);
                } else if is_sd_reader(&function) {
                    let set_up = sdhci::bind(&function, &mut cards);
                    bound(&function, "radix-sdhci", "SD card reader", set_up);
                } else if let Some(chip) = realtek_reader(&function) {
                    let set_up = sdhci::bind_realtek(&function, chip, &mut cards);
                    bound(&function, "radix-rtsx", "Realtek card reader", set_up);
                } else if function.class() == radix_nvme::PCI_CLASS {
                    nvme::bind(&function, &mut controllers);
                } else if crate::i2c::designware::is_lpss(&function) {
                    crate::i2c::designware::bind_lpss(&function);
                } else if let Some(kind) = crate::serial::pci::identify(&function) {
                    crate::serial::pci::bind(&function, kind);
                } else if let Some(card) = crate::net::identify(&function) {
                    crate::net::bind_card(&function, card);
                } else if crate::display::firmware_shows_on(&function) {
                    set_driver(function.address(), "simple-framebuffer");
                } else {
                    crate::usb::found(&function);
                }
            },
        );
        log_roots(number, first_bus, &on_root);
    }
    crate::usb::bind_found();
    ahci::start();
    let plural = |n: usize, one: &'static str, many: &'static str| if n == 1 { one } else { many };
    let mut on_ide = TextBuf::<64>::new();
    if ide > 0 {
        let _ = write!(on_ide, ", {ide} IDE {}", plural(ide, "disk", "disks"));
    }
    if cards > 0 {
        let _ = write!(on_ide, ", {cards} SD {}", plural(cards, "card", "cards"));
    }
    if scsi > 0 {
        let _ = write!(on_ide, ", {scsi} SCSI {}", plural(scsi, "disk", "disks"));
    }
    if optical > 0 {
        let _ = write!(on_ide, ", {optical} optical {}", plural(optical, "drive", "drives"));
    }
    info!(
        "PCI: {functions} {} on {count} {}; {disks} virtio {}, {sata} SATA {}, {controllers} NVMe \
         {}{on_ide}",
        plural(functions, "function", "functions"),
        plural(count, "segment", "segments"),
        plural(disks, "disk", "disks"),
        plural(sata, "disk", "disks"),
        plural(controllers, "controller", "controllers")
    );
    SCANNED.store(true, Ordering::Release);
}

/// Records that `driver` took `function`, or records and logs why `what`
/// could not be set up. Kept out of the frame of `init`'s scan.
#[inline(never)]
fn bound(function: &Function, driver: &'static str, what: &str, set_up: Result<(), &'static str>) {
    let address = function.address();
    match set_up {
        Ok(()) => set_driver(address, driver),
        Err(why) => {
            set_failure(address, driver, &why);
            warn!("Disk: could not set up the {what} at {address}: {why}");
        }
    }
}

/// Keeps the root buses of `segment` that had functions, and logs each
/// beyond `first_bus`, the one the scan starts from: those are the
/// second socket's or the other quadrants' buses, which only the peer
/// root probe finds. `on_root` counts the functions found on each bus.
fn log_roots(segment: u16, first_bus: u8, on_root: &[u16; 256]) {
    for root in 0..=u8::MAX {
        let count = on_root[usize::from(root)];
        if count == 0 {
            continue;
        }
        remember_root(segment, root);
        if root != first_bus {
            let what = if count == 1 { "function" } else { "functions" };
            info!("PCI: root bus {segment:04x}:{root:02x} beyond the first, with {count} {what}");
        }
    }
}

/// Whether `function` is an IDE controller, or a SATA controller in IDE
/// mode, which shows itself as one.
fn is_ide(function: &Function) -> bool {
    let (class, subclass, _) = function.class();
    (class, subclass) == radix_ide::PCI_CLASS
}

/// Whether `function` is an SD host controller, as a card reader is.
fn is_sd_reader(function: &Function) -> bool {
    let (class, subclass, _) = function.class();
    (class, subclass) == radix_sdhci::PCI_CLASS
}

/// The Realtek card reader `function` is, if it is one of those
/// `radix-rtsx` drives: no SD host controller, but a device of Realtek's
/// own (ADR 0448).
fn realtek_reader(function: &Function) -> Option<radix_rtsx::Chip> {
    let (class, _, _) = function.class();
    radix_rtsx::Chip::of(function.vendor_id(), function.device_id(), class)
}

/// Logs a function: where it is, its IDs and what its class says it is.
/// `numa_root` is the segment and root bus whose NUMA node it has.
fn describe(function: &Function, numa_root: (u16, u8)) {
    let (class, subclass, interface) = function.class();
    let full = {
        let mut found = FUNCTIONS.lock();
        // The first place free: the end, or one a card left.
        let count = found.1;
        let place = found.0[..count].iter().position(Option::is_none).unwrap_or(count);
        if place < MAX_FUNCTIONS {
            found.0[place] = Some(PciFunction {
                address: function.address(),
                vendor: function.vendor_id(),
                device: function.device_id(),
                class: (u32::from(class) << 16) | (u32::from(subclass) << 8) | u32::from(interface),
                revision: function.revision(),
                subsystem: function.subsystem(),
                numa_root,
                driver: None,
                config: function.config().clone(),
            });
            found.1 = count.max(place + 1);
        }
        place >= MAX_FUNCTIONS
    };
    if full && !FULL_WARNED.swap(true, Ordering::Relaxed) {
        warn!("PCI: more than {MAX_FUNCTIONS} functions; the ones after these are not listed");
    }
    let what = match (class, subclass) {
        (0x01, 0x00) => "SCSI controller",
        (0x01, 0x01) => "IDE controller",
        (0x01, 0x06) => "SATA controller",
        (0x01, 0x08) => "NVMe controller",
        (0x01, _) => "storage controller",
        (0x02, 0x00) => "Ethernet controller",
        (0x02, 0x80) => "network controller",
        (0x02, _) => "network controller",
        (0x03, _) => "display controller",
        (0x04, 0x03) => "audio device",
        (0x04, _) => "multimedia device",
        (0x05, _) => "memory controller",
        (0x06, 0x00) => "host bridge",
        (0x06, 0x01) => "ISA bridge",
        (0x06, 0x04) => "PCI bridge",
        (0x06, _) => "bridge",
        (0x07, _) => "communication controller",
        (0x08, 0x05) => "SD host controller",
        (0x08, _) => "system peripheral",
        (0x0c, 0x03) => "USB controller",
        (0x0c, 0x05) => "SMBus controller",
        (0x0c, _) => "serial bus controller",
        (0x0d, _) => "wireless controller",
        (0x10, _) => "encryption controller",
        (0x11, _) => "signal processing controller",
        (0xff | 0x00, _) => "unclassified device",
        _ => "device",
    };
    let virtio = if device_type(function).is_some() { ", virtio" } else { "" };
    info!(
        "PCI: {} {:04x}:{:04x} class {class:02x}{subclass:02x}{interface:02x}: {what}{virtio}",
        function.address(),
        function.vendor_id(),
        function.device_id()
    );
}

/// What a disk's line in the log says of its sectors: nothing for those
/// of 512 bytes, else their size (a disk with 4 KiB sectors).
fn sector_note(info: &Info) -> TextBuf<24> {
    let mut note = TextBuf::new();
    if info.logical_block != radix_block::SECTOR as u32 {
        let _ = write!(note, ", {}-byte sectors", info.logical_block);
    }
    note
}

/// Reads the partition table of the disk `name` and registers each
/// partition.
fn partitions(name: &Name, device: &DeviceRef) {
    let mut read = |sector: u64, out: &mut [u8; 512]| {
        radix_block::read_sector(&**device, sector, out).map_err(|_| partition::Error::Io)
    };
    partitions_read(name, device, &mut read);
}

/// [`partitions`], with the table's sectors read by `read`: a USB disk's
/// thread reads them itself.
fn partitions_read(name: &Name, device: &DeviceRef, read: partition::ReadSector<'_>) {
    for part in table(name, device, read).iter().flatten() {
        add_partition(name, device, part);
    }
}

/// The partitions of the disk `name`, whose block device is `device`, as
/// its table read by `read` has them, logged; `None` if it has no table,
/// or the table could not be read.
fn table(
    name: &Name,
    device: &DeviceRef,
    read: partition::ReadSector<'_>,
) -> Option<radix_block::mem::KVec<partition::Partition>> {
    let info = device.info();
    let (scheme, found) = match partition::read(info.sectors, info.unit(), read) {
        Ok(read) => read,
        Err(err) => {
            warn!("Disk: {name}: {err}");
            return None;
        }
    };
    let scheme = match scheme {
        partition::Scheme::None => {
            info!("Disk: {name} has no partition table; it is used whole");
            return None;
        }
        partition::Scheme::Mbr => "an MBR",
        partition::Scheme::Gpt => "a GPT",
        partition::Scheme::GptBackup => {
            warn!(
                "Disk: {name}: its GPT's primary header or entries are damaged; using the backup"
            );
            "a GPT"
        }
    };
    let count = found.len();
    info!(
        "Disk: {name} has {scheme} with {count} {}",
        if count == 1 { "partition" } else { "partitions" }
    );
    Some(found)
}

/// Registers partition `part` of the disk `name`, whose block device is
/// `device`, and logs it.
fn add_partition(name: &Name, device: &DeviceRef, part: &partition::Partition) {
    if let Some(entry) = partition_entry(name, device, part) {
        register(entry);
    }
}

/// The entry of partition `part` of the disk `name`, whose block device
/// is `device`, logged; `None` when memory runs out.
#[inline(never)]
fn partition_entry(name: &Name, device: &DeviceRef, part: &partition::Partition) -> Option<Entry> {
    let slice = radix_block::Slice::new(device.clone(), part.first, part.sectors)?;
    let slice = radix_vfs::mem::arc(slice).ok()?;
    let mut part_name = Name::new();
    let digit = name.as_str().ends_with(|c: char| c.is_ascii_digit());
    let _ = write!(part_name, "{name}{}{}", if digit { "p" } else { "" }, part.number);
    let mut kind = TextBuf::<48>::new();
    match part.kind {
        partition::Kind::Mbr(byte) => {
            let _ = write!(kind, "type {byte:#04x}");
        }
        partition::Kind::Gpt(_) => {
            let _ = kind.write_str("GPT");
            let mut label = part.name().peekable();
            if label.peek().is_some() {
                let _ = kind.write_str(" \"");
                for c in label {
                    let _ = kind.write_char(c);
                }
                let _ = kind.write_char('"');
            }
        }
    }
    info!(
        "Disk: {part_name}: {} from sector {}, {kind}{}",
        Size(part.sectors * radix_block::SECTOR),
        part.first,
        if part.truncated { ", cut to the disk's end (its table has it reach past)" } else { "" }
    );
    let device: DeviceRef = slice;
    let place =
        Place { number: part.number, first: part.first, kind: part.kind, unique: part.unique };
    Some(Entry { name: part_name, device, place: Some(place), transport: None, ident: None })
}

/// A size for the log, in the largest binary unit it reaches, with a
/// tenth when it is not a whole number of them: `1.4 MiB` for a floppy
/// disk, `32 MiB`.
pub(crate) struct Size(pub(crate) u64);

impl core::fmt::Display for Size {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (unit, shift) = [("GiB", 30), ("MiB", 20), ("KiB", 10)]
            .into_iter()
            .find(|&(_, shift)| self.0 >> shift != 0)
            .unwrap_or(("bytes", 0));
        let whole = self.0 >> shift;
        let tenths = ((self.0 - (whole << shift)) * 10) >> shift;
        match tenths {
            0 => write!(f, "{whole} {unit}"),
            _ => write!(f, "{whole}.{tenths} {unit}"),
        }
    }
}

/// Adds a disk or partition under `name`, to `/devices` and `/kernel/block`.
fn register(entry: Entry) {
    let (name, device) = (entry.name.clone(), entry.device.clone());
    {
        let mut disks = DISKS.lock();
        let disks =
            disks.get_or_insert_with(|| alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP)));
        if disks.try_reserve(1).is_err() {
            warn!("Disk: out of memory registering {name}");
            return;
        }
        let _ = disks.push_within_capacity(Listed::new(entry));
    }
    super::devfs::add_block(name.as_str(), device);
}

/// Sets what the disk `name` says it is: an SD card slot's is the card's
/// in it, and none while it is empty (ADR 0437).
fn set_ident(name: &Name, ident: Option<Ident>) {
    let mut disks = DISKS.lock();
    let Some(disks) = disks.as_mut() else { return };
    let mut entries = disks.iter_mut().map(|listed| &mut listed.entry);
    if let Some(entry) = entries.find(|entry| entry.name.as_str() == name.as_str()) {
        entry.ident = ident;
    }
}

/// Takes the disk `name` and its partitions out of the kernel's list,
/// `/devices` and `/kernel/block`: it is gone. Those who opened them keep
/// them, and their requests fail; what is mounted from them is lost, and
/// unmounts though it cannot be written (ADR 0163).
fn unregister(name: &str) {
    let ours = |other: &str| of_disk(name, other);
    // Before they leave the list, so that whoever sees them gone may
    // unmount what was mounted from them.
    if let Some(vfs) = super::vfs() {
        vfs.lose(ours);
    }
    let mut names = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    {
        let mut disks = DISKS.lock();
        let Some(disks) = disks.as_mut() else { return };
        // The entries go after the lock is let go: a block device's last
        // reference may go with them.
        let mut at = 0;
        while at < disks.len() {
            if ours(disks[at].entry.name.as_str()) {
                if names.try_reserve(1).is_err() {
                    break;
                }
                let _ = names.push_within_capacity(disks.remove(at).entry);
            } else {
                at += 1;
            }
        }
    }
    for entry in &names {
        super::devfs::remove_block(entry.name.as_str());
    }
}

/// Whether `other` is the disk `disk`, one of its partitions, or a
/// BitLocker volume unlocked on them: `sdb`, `sdb1`, `sdb1-unlocked`,
/// `nvme0n1p2`. A disk whose name ends in a digit has a `p` before its
/// partitions' numbers, so that `cd1` is not taken for `cd10`'s disk, nor
/// `nvme0n1` for `nvme0n10`'s.
fn of_disk(disk: &str, other: &str) -> bool {
    let Some(rest) = other.strip_prefix(disk) else { return false };
    let rest = rest.strip_suffix(UNLOCKED).unwrap_or(rest);
    let digit = disk.ends_with(|c: char| c.is_ascii_digit());
    let number = if digit && !rest.is_empty() { rest.strip_prefix('p') } else { Some(rest) };
    number.is_some_and(|number| number.bytes().all(|b| b.is_ascii_digit()))
}

/// How a [`replace`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replaced {
    Done,
    /// The mount table is busy: nothing changed, and the driver tries
    /// again soon.
    Busy,
    /// The drive is gone.
    Gone,
}

/// Puts `device`, a medium's with the partitions `parts`, in the place of
/// the drive `name`'s, under the same name, and counts the change on
/// `drive`: a medium went in or came out (ADR 0430). The medium before
/// goes as an unplugged disk does: with `lose`, what was mounted from it
/// is lost first; its partitions and the BitLocker volumes unlocked on it
/// leave `/devices` and `/kernel/block`, retired, so that whoever still
/// has one open writes nowhere. Whoever has its own device open keeps it,
/// and its driver fails their requests.
///
/// The driver's thread calls this, and the thread may serve the disks an
/// unmount is syncing, with the mount table held: the mounts are lost
/// only if the table is free ([`radix_vfs::mount::Vfs::try_lose`]), and
/// nothing changes if it is not.
///
/// The list changes, and the count with it, under one hold of its lock,
/// so that volumed(8), which reads the count before and after the list,
/// never sees a medium's partitions without the count that says a medium
/// went in, and takes them for partitions made by partitioning the disk.
fn replace(
    name: &Name,
    device: DeviceRef,
    parts: &[partition::Partition],
    (drive, lose): (&Drive, bool),
) -> Replaced {
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let (mut coming, mut nodes, mut gone) = (
        alloc::vec::Vec::new_in(heap),
        alloc::vec::Vec::new_in(heap),
        alloc::vec::Vec::new_in(heap),
    );
    if coming.try_reserve(parts.len()).is_err() || nodes.try_reserve(parts.len()).is_err() {
        warn!("Disk: {name}: out of memory for its medium's partitions");
    }
    for part in parts {
        if coming.len() < coming.capacity()
            && let Some(entry) = partition_entry(name, &device, part)
        {
            let _ = nodes.push_within_capacity((entry.name.clone(), entry.device.clone()));
            let _ = coming.push_within_capacity(entry);
        }
    }
    let name = name.as_str();
    if lose
        && let Some(vfs) = super::vfs()
        && vfs.try_lose(|other| of_disk(name, other)).is_none()
    {
        return Replaced::Busy;
    }
    // Dropped after the lock is let go, as its last reference may be.
    let mut old = None;
    {
        let mut disks = DISKS.lock();
        let Some(disks) = disks.as_mut() else { return Replaced::Gone };
        if gone.try_reserve(disks.len()).is_err() || disks.try_reserve(coming.len()).is_err() {
            // As if the drive had gone: its medium's requests fail.
            warn!("Disk: {name}: out of memory changing its medium");
            return Replaced::Gone;
        }
        let mut at = 0;
        while at < disks.len() {
            let other = disks[at].entry.name.as_str();
            if other == name {
                old = Some(core::mem::replace(&mut disks[at].entry.device, device.clone()));
                at += 1;
            } else if of_disk(name, other) {
                let _ = gone.push_within_capacity(disks.remove(at).entry);
            } else {
                at += 1;
            }
        }
        if old.is_some() {
            while !coming.is_empty() {
                let _ = disks.push_within_capacity(Listed::new(coming.remove(0)));
            }
            // Told of by `add_block` below, once the files are in place.
            drive.count_change();
        }
    }
    for entry in &gone {
        super::devfs::remove_block(entry.name.as_str());
        entry.device.retire();
    }
    if old.is_none() {
        return Replaced::Gone;
    }
    // In place of the node there, with no moment without one.
    super::devfs::add_block(name, device);
    for (part, device) in nodes {
        super::devfs::add_block(part.as_str(), device);
    }
    Replaced::Done
}

/// Whether anything uses the disk `name`, one of its partitions, or a
/// BitLocker volume unlocked on them, as GET_IN_USE says of each: a
/// drive's medium is not ejected while one does (ADR 0430).
pub fn in_use(name: &str) -> bool {
    parts_of(name).iter().any(|(_, device)| super::uses(device) != 0)
}

/// [`in_use`], for the drive's driver's thread, which locks its medium in
/// while it is used: without waiting for the mount table, `None` while
/// another holds it ([`super::uses_now`]).
fn in_use_now(name: &str) -> Option<bool> {
    let mut used = false;
    for (_, device) in &parts_of(name) {
        used |= super::uses_now(device)? != 0;
    }
    Some(used)
}

/// Empties the write cache of the disk `name`, which is let go of next.
fn flush(name: &str) {
    if let Some((name, device)) = parts_of(name).first() {
        empty_cache(name, device);
    }
}

/// The names and devices of the disk `name`: it, its partitions, and the
/// BitLocker volumes unlocked on them.
fn parts_of(name: &str) -> alloc::vec::Vec<(Name, DeviceRef), Kmalloc> {
    let mut parts = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    for_each(|entry| {
        if of_disk(name, entry.name.as_str()) && parts.try_reserve(1).is_ok() {
            let _ = parts.push_within_capacity((entry.name.clone(), entry.device.clone()));
        }
    });
    // Used without the list's lock, which `uses` takes.
    parts
}

/// At the end of boot, before the first program: waits for the first
/// look of every optical drive and floppy drive found, so that a disc or
/// a disk in one at boot is there for Spark.
pub fn wait_for_discs() {
    optical::wait_for_discs();
    floppy::wait_for_disks();
}

/// Readies every disk for the power to go: empties each one's write
/// cache, and tells each NVMe controller and RAID controller to shut
/// down. Runs once the filesystems have written back what they hold,
/// before the machine is powered off, restarted or halted; requests after
/// it may fail.
pub fn shutdown() {
    for_each_in_turn(|name, device, _| empty_cache(name, device));
    nvme::shutdown();
    megaraid::shutdown();
}

/// Has every disk rest while the machine sleeps: empties its write cache,
/// and stops its platters if it has some and its driver can. Runs once the
/// filesystems have written back what they hold. The next request wakes a
/// disk, which takes one with platters a few seconds.
pub fn rest() {
    for_each_in_turn(|name, device, whole| {
        if !whole {
            return;
        }
        empty_cache(name, device);
        match device.stand_by() {
            Ok(()) | Err(radix_block::Error::Unsupported) => {}
            Err(err) => warn!("Disk: {name} could not be stopped: {err}"),
        }
    });
}

/// Empties the write cache of the disk or partition `name`, and says so in
/// the log if it cannot.
fn empty_cache(name: &Name, device: &DeviceRef) {
    if let Err(err) = device.flush() {
        warn!("Disk: {name}: its write cache could not be emptied: {err}");
    }
}

/// The name a disk or partition was registered under.
pub fn name_of(device: &DeviceRef) -> Option<Name> {
    let disks = DISKS.lock();
    let mut entries = disks.as_ref()?.iter().map(|listed| &listed.entry);
    entries.find(|entry| Arc::ptr_eq(&entry.device, device)).map(|entry| entry.name.clone())
}

/// Calls `f` with the name and device of each disk and partition, and
/// whether it is a whole disk, in the order of their names, with the list
/// unlocked: for an `f` that waits for the disk. A USB disk's requests are
/// carried out by a thread that also takes the list's lock ([`parts_of`]),
/// so a request made with the list locked could wait for good. Needs no
/// memory, which a machine about to end may lack.
fn for_each_in_turn(mut f: impl FnMut(&Name, &DeviceRef, bool)) {
    let mut last = Name::new();
    loop {
        let next = {
            let disks = DISKS.lock();
            let entries = disks.iter().flatten().map(|listed| &listed.entry);
            let left = entries.filter(|e| e.name.as_str() > last.as_str());
            left.min_by(|a, b| a.name.as_str().cmp(b.name.as_str()))
                .map(|e| (e.name.clone(), e.device.clone(), e.place.is_none()))
        };
        let Some((name, device, whole)) = next else { return };
        f(&name, &device, whole);
        last = name;
    }
}

/// Calls `f` with each disk and partition, in the order they were found,
/// with the list locked: `f` must not wait for a disk
/// ([`for_each_in_turn`]).
pub fn for_each(mut f: impl FnMut(&Entry)) {
    let disks = DISKS.lock();
    for listed in disks.iter().flatten() {
        f(&listed.entry);
    }
}

/// The number of the disk or partition `name`, higher than that of each one
/// found before it. A disk that is plugged in again has another number,
/// though its name be the same.
pub fn sequence(name: &str) -> Option<u64> {
    let disks = DISKS.lock();
    let listed = disks.as_ref()?.iter().find(|listed| listed.entry.name.as_str() == name)?;
    Some(listed.sequence)
}

/// Whether the BitLocker volume on the disk or partition `name` is
/// unlocked: a device named after it with `-unlocked` after it is there.
pub fn is_unlocked(name: &str) -> bool {
    for_each_find(|entry| {
        entry.name.as_str().strip_suffix(UNLOCKED).is_some_and(|locked| locked == name)
    })
}

/// Whether `name` is one of the partitions of the disk `disk`: `vda1` of
/// `vda`, `nvme0n1p2` of `nvme0n1`.
fn partition_of(disk: &str, name: &str) -> bool {
    let Some(rest) = name.strip_prefix(disk) else { return false };
    let digit = disk.ends_with(|c: char| c.is_ascii_digit());
    let rest = if digit { rest.strip_prefix('p') } else { Some(rest) };
    rest.is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Re-reads of partition tables, one at a time: two at once could add a
/// partition twice.
static REREAD: Mutex<()> = Mutex::new(());

/// REREAD_PARTITIONS: reads the partition table of the disk `device`
/// again (ADR 0301). The partitions it has where they were, of the sizes
/// they were, stay; those it no longer has go, retired, so that what has
/// them open writes nowhere; those new to it come. Refused with `in_use`,
/// before anything changes, if one that would go is in use, or the disk.
#[inline(never)]
fn reread(device: &DeviceRef) -> Result<(), Status> {
    let _one = REREAD.lock();
    let mut disk = None;
    for_each(|entry| {
        if Arc::ptr_eq(&entry.device, device) {
            disk = Some((entry.name.clone(), entry.place.is_none()));
        }
    });
    let Some((name, whole)) = disk else { return Err(Kernel::InvalidArgument.status(0)) };
    if !whole || name.as_str().ends_with(UNLOCKED) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let info = device.info();
    let mut read = |sector: u64, out: &mut [u8; 512]| {
        radix_block::read_sector(&**device, sector, out).map_err(|_| partition::Error::Io)
    };
    let (scheme, found) = partition::read(info.sectors, info.unit(), &mut read).map_err(|err| {
        warn!("Disk: {name}: {err}");
        match err {
            partition::Error::Io => FileError::Io.status(0),
            partition::Error::Damaged(_) => FileError::Corrupt.status(0),
            partition::Error::NoMemory => Kernel::NoMemory.status(0),
        }
    })?;
    // The partitions there are: whether each stays, and who uses those
    // that would not.
    let mut going = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    let mut staying = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    // Those that stay and reach further: grown in place, in use or not,
    // as a cloud machine's root partition is once its disk is larger
    // (ADR 0327).
    let mut growing = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    let mut listed = Ok(());
    for_each(|entry| {
        let Some(place) = entry.place else { return };
        if listed.is_err() || !partition_of(name.as_str(), entry.name.as_str()) {
            return;
        }
        let sectors = entry.device.info().sectors;
        let same = |p: &&partition::Partition| p.number == place.number && p.first == place.first;
        let now = found.iter().find(same).map(|p| p.sectors);
        let stays = now.is_some_and(|now| now >= sectors);
        if let Some(now) = now.filter(|&now| now > sectors) {
            listed = growing.try_reserve(1).map_err(|_| Kernel::NoMemory.status(0));
            let _ = growing.push_within_capacity((entry.name.clone(), entry.device.clone(), now));
        }
        let list = if stays { &mut staying } else { &mut going };
        if listed.is_ok() {
            listed = list.try_reserve(1).map_err(|_| Kernel::NoMemory.status(0));
        }
        let _ = list.push_within_capacity((place.number, entry.device.clone()));
    });
    listed?;
    let coming = {
        let mut coming = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        for part in &found {
            if !staying.iter().any(|(number, _)| *number == part.number) {
                coming.try_reserve(1).map_err(|_| Kernel::NoMemory.status(0))?;
                let _ = coming.push_within_capacity(part);
            }
        }
        coming
    };
    let changes = !going.is_empty() || !coming.is_empty();
    if changes && super::uses(device) != 0 {
        warn!("Disk: {name}: its partition table was not read again: the disk is in use");
        return Err(FileError::InUse.status(0));
    }
    for (number, part) in &going {
        if super::uses(part) != 0 {
            warn!(
                "Disk: {name}: its partition table was not read again: partition {number}, \
                 which it changes, is in use"
            );
            return Err(FileError::InUse.status(0));
        }
    }
    // The partitions that stay take the kinds the table gives them now.
    {
        let mut disks = DISKS.lock();
        for Listed { entry, .. } in disks.iter_mut().flatten() {
            let Some(place) = entry.place.as_mut() else { continue };
            if !partition_of(name.as_str(), entry.name.as_str()) {
                continue;
            }
            if let Some(part) = found.iter().find(|p| p.number == place.number) {
                place.kind = part.kind;
            }
        }
    }
    // Those that go, retired once they are out of the list.
    let mut gone = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    {
        let mut disks = DISKS.lock();
        let Some(disks) = disks.as_mut() else { return Ok(()) };
        let mut at = 0;
        while at < disks.len() {
            let leaves = going.iter().any(|(_, part)| Arc::ptr_eq(part, &disks[at].entry.device));
            if leaves && gone.try_reserve(1).is_ok() {
                let _ = gone.push_within_capacity(disks.remove(at).entry);
            } else {
                at += 1;
            }
        }
    }
    for entry in &gone {
        super::devfs::remove_block(entry.name.as_str());
        entry.device.retire();
        info!("Disk: {}: gone from {name}'s partition table", entry.name);
    }
    for part in &coming {
        add_partition(&name, device, part);
    }
    for (part, slice, sectors) in &growing {
        if slice.grow(*sectors) {
            info!("Disk: {part} grew to {}, in place", Size(sectors * radix_block::SECTOR));
        }
    }
    let scheme = match scheme {
        partition::Scheme::None => "no partition table",
        partition::Scheme::Mbr => "an MBR",
        partition::Scheme::Gpt | partition::Scheme::GptBackup => "a GPT",
    };
    info!(
        "Disk: {name}'s partition table read again: {scheme} with {} {}, {} new, {} grown, {} \
         gone",
        found.len(),
        if found.len() == 1 { "partition" } else { "partitions" },
        coming.len(),
        growing.len(),
        gone.len()
    );
    Ok(())
}

/// radix-block(2)'s `control` requests on `device`: `argument` is the
/// caller's address of the value a request writes or reads, and
/// `may_write` whether the caller's capability has the write right, which
/// DISCARD, FLUSH, SWAP_ON, SWAP_OFF, REREAD_PARTITIONS and FORMAT_TRACK
/// need, and UNLOCK but to unlock read-only; EJECT does not, as on Linux,
/// nor REREAD_PARTITIONS on a floppy drive, which looks for a disk.
/// `may_read` is whether it has the read right, which READ_TOC and
/// READ_AUDIO need; MMC_COMMAND needs one or the other, as its command
/// asks or writes. Any other request is not one of a block device.
pub fn control(
    device: &DeviceRef,
    request: u32,
    argument: u64,
    (may_read, may_write): (bool, bool),
) -> Result<(), Status> {
    let info = device.info();
    let put = |bytes: &[u8]| {
        if <Arch as UserMode>::copy_to_user(argument, bytes) {
            Ok(())
        } else {
            Err(Kernel::BadAddress.status(0))
        }
    };
    match request {
        request::GET_SIZE_BYTES => put(&(info.sectors * radix_block::SECTOR).to_le_bytes()),
        request::GET_SIZE_SECTORS => put(&info.sectors.to_le_bytes()),
        request::GET_SECTOR_SIZE => put(&info.logical_block.to_le_bytes()),
        request::GET_PHYSICAL_BLOCK_SIZE | request::GET_MINIMUM_IO => {
            put(&info.block_size.to_le_bytes())
        }
        request::GET_OPTIMAL_IO | request::GET_ALIGNMENT_OFFSET | request::GET_DISCARD_ZEROES => {
            put(&0u32.to_le_bytes())
        }
        request::GET_READ_ONLY => put(&u32::from(info.read_only).to_le_bytes()),
        request::GET_ROTATIONAL => put(&u16::from(info.rotational).to_le_bytes()),
        // A look for a disk in a floppy drive writes nothing, as EJECT
        // does not: it needs no write right.
        request::REREAD_PARTITIONS if floppy_drive(device).is_some() => look(device),
        // An optical drive's disc looked at afresh, once burned (ADR 0449).
        request::REREAD_PARTITIONS if may_write && held(device).is_some() => released(device),
        request::MMC_COMMAND => mmc_command(device, argument, (may_read, may_write)),
        request::DISCARD
        | request::FLUSH
        | request::SWAP_ON
        | request::SWAP_OFF
        | request::REREAD_PARTITIONS
        | request::FORMAT_TRACK
            if !may_write =>
        {
            Err(Kernel::MissingRights.status(0))
        }
        request::READ_TOC | request::READ_AUDIO if !may_read => {
            Err(Kernel::MissingRights.status(0))
        }
        request::DISCARD => {
            let mut range = [0u8; 16];
            if !<Arch as UserMode>::copy_from_user(&mut range, argument) {
                return Err(Kernel::BadAddress.status(0));
            }
            let (pair, _) = range.as_chunks::<8>();
            let (start, len) = (u64::from_le_bytes(pair[0]), u64::from_le_bytes(pair[1]));
            // Whole logical blocks, as Linux takes them.
            let (sector, block) = (radix_block::SECTOR, u64::from(info.logical_block));
            let fits = start.checked_add(len).is_some_and(|end| end <= info.sectors * sector);
            if !start.is_multiple_of(block) || !len.is_multiple_of(block) || !fits {
                return Err(Kernel::InvalidArgument.status(1));
            }
            if len == 0 {
                return Ok(());
            }
            device.discard(start / sector, len / sector).map_err(block_status)
        }
        request::FLUSH => device.flush().map_err(block_status),
        request::SWAP_ON => {
            let mut flags = [0u8; 4];
            if !<Arch as UserMode>::copy_from_user(&mut flags, argument) {
                return Err(Kernel::BadAddress.status(0));
            }
            crate::swap::on(device, u32::from_le_bytes(flags))
        }
        request::SWAP_OFF => crate::swap::off(device),
        request::GET_HEALTH => health(device, argument),
        request::SELF_TEST => self_test(device, argument, may_write),
        request::GET_IN_USE => put(&super::uses(device).to_le_bytes()),
        request::REREAD_PARTITIONS => reread(device),
        request::UNLOCK => unlock(device, argument, may_write),
        request::EJECT => eject(device, may_write),
        request::FORMAT_TRACK => format_track(device, argument),
        request::READ_TOC => read_toc(device, argument),
        request::READ_AUDIO => read_audio(device, argument),
        _ => Err(Kernel::NotTerminal.status(0)),
    }
}

/// The optical drive `device` is, if it is one, empty, with a music CD in
/// it, or with a disc of data.
fn optical_drive(device: &DeviceRef) -> Option<removable::DriveRef> {
    let name = name_of(device)?;
    removable::find(name.as_str()).filter(|drive| drive.kind() == removable::Kind::Optical)
}

/// Has the optical drive `device` is run `cdb` for a request (ADR 0447),
/// with a buffer of `length` bytes for its answer, which goes to the
/// caller's `buffer`.
fn ask_drive(
    device: &DeviceRef,
    cdb: radix_scsi::Cdb,
    length: usize,
    buffer: u64,
) -> Result<(), Status> {
    use self::removable::{Asked, CommandError};
    let drive = optical_drive(device).ok_or(Kernel::NotSupported.status(0))?;
    let mut data = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if data.try_reserve_exact(length).is_err() {
        return Err(Kernel::NoMemory.status(0));
    }
    while data.len() < length && data.push_within_capacity(0u8).is_ok() {}
    let data = drive.command(Asked::read(cdb, data)).map_err(|why| match why {
        CommandError::NoDisc => FileError::NoDevice.status(0),
        CommandError::Refused => Kernel::InvalidArgument.status(0),
        CommandError::Failed | CommandError::Checked(_) => FileError::Io.status(0),
    })?;
    if <Arch as UserMode>::copy_to_user(buffer, &data) {
        Ok(())
    } else {
        Err(Kernel::BadAddress.status(0))
    }
}

/// READ_TOC: the table of contents of the disc in the optical drive
/// `device` is, in the format the caller's `argument` names, into its
/// buffer (ADR 0447).
fn read_toc(device: &DeviceRef, argument: u64) -> Result<(), Status> {
    use radix_scsi::{Cdb, mmc::toc_format};
    let mut bytes = [0u8; request::READ_TOC_SIZE as usize];
    if !<Arch as UserMode>::copy_from_user(&mut bytes, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]));
    let (format, track, buffer, length) = (word(0), word(4), long(8), long(16));
    let format = match format {
        request::TOC_TRACKS => toc_format::TOC,
        request::TOC_SESSIONS => toc_format::SESSION,
        request::TOC_FULL => toc_format::FULL,
        request::TOC_CD_TEXT => toc_format::CD_TEXT,
        _ => return Err(Kernel::InvalidArgument.status(0)),
    };
    let (Ok(track), Ok(length)) = (u8::try_from(track), u16::try_from(length)) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    if length == 0 {
        return Ok(());
    }
    ask_drive(device, Cdb::read_toc(format, track, length), usize::from(length), buffer)
}

/// READ_AUDIO: the sectors of audio the caller's `argument` names, of the
/// music CD in the optical drive `device` is, into its buffer (ADR 0447).
fn read_audio(device: &DeviceRef, argument: u64) -> Result<(), Status> {
    use radix_scsi::{Cdb, mmc::AUDIO_SECTOR};
    let mut bytes = [0u8; request::READ_AUDIO_SIZE as usize];
    if !<Arch as UserMode>::copy_from_user(&mut bytes, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let (first, count) = (word(0), word(4));
    let buffer = u64::from_le_bytes(bytes[8..16].try_into().unwrap_or([0; 8]));
    if count == 0 || count > request::READ_AUDIO_MAX {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let length = (count * AUDIO_SECTOR) as usize;
    ask_drive(device, Cdb::read_cd_audio(first, count), length, buffer)
}

/// MMC_COMMAND: the recording command the caller's `argument` holds, run
/// on the optical drive `device` is if radix_scsi::recording passes it,
/// and the drive's answer written back (ADR 0449). One that writes holds
/// the drive.
fn mmc_command(
    device: &DeviceRef,
    argument: u64,
    (may_read, may_write): (bool, bool),
) -> Result<(), Status> {
    use self::removable::{Asked, CommandError};
    use radix_scsi::recording::{self, Direction};
    let mut bytes = [0u8; request::MMC_COMMAND_SIZE as usize];
    if !<Arch as UserMode>::copy_from_user(&mut bytes, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    let (words, _) = bytes[16..40].as_chunks::<8>();
    let [timing, buffer, length] = [0, 1, 2].map(|at| u64::from_le_bytes(words[at]));
    let (seconds, reserved) = (timing as u32, (timing >> 32) as u32);
    let drive = optical_drive(device).ok_or(Kernel::NotSupported.status(0))?;
    let passed = recording::passed(&bytes[..16]).ok_or(Kernel::InvalidArgument.status(0))?;
    let (Ok(length), true) = (usize::try_from(length), reserved == 0) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    if length > request::MMC_COMMAND_MAX as usize || seconds > request::MMC_TIMEOUT_MAX {
        return Err(Kernel::InvalidArgument.status(0));
    }
    if !(if passed.writes { may_write } else { may_read }) {
        return Err(Kernel::MissingRights.status(0));
    }
    let length = if passed.direction == Direction::None { 0 } else { length };
    let mut data = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if data.try_reserve_exact(length).is_err() {
        return Err(Kernel::NoMemory.status(0));
    }
    while data.len() < length && data.push_within_capacity(0u8).is_ok() {}
    let to_drive = passed.direction == Direction::ToDrive;
    if to_drive && !<Arch as UserMode>::copy_from_user(&mut data, buffer) {
        return Err(Kernel::BadAddress.status(0));
    }
    let cdb = radix_scsi::Cdb::new(&bytes[..passed.length]);
    if cdb.bytes()[0] == recording::opcode::MODE_SELECT_10 && !recording::mode_select_allowed(&data)
    {
        return Err(Kernel::InvalidArgument.status(0));
    }
    // A command that writes holds the drive; any command keeps a hold, as
    // burn(1) asks how far a blank or a close has come.
    let holds = passed.writes || drive.is_held(crate::sched::now_ns());
    if holds {
        drive.hold(crate::sched::now_ns());
    }
    let timeout_ms = if seconds == 0 { 30_000 } else { seconds * 1000 };
    let asked = Asked { cdb, data, to_drive, timeout_ms, raw: true };
    let (moved, sense) = match drive.command(asked) {
        Ok(data) => (data, [0u8; 3]),
        Err(CommandError::Checked(sense)) => {
            (Vec::new_in(HEAP.with(Flags::MAY_SLEEP)), [sense.key, sense.asc, sense.ascq])
        }
        Err(CommandError::NoDisc | CommandError::Refused | CommandError::Failed) => {
            return Err(FileError::Io.status(0));
        }
    };
    if holds {
        // Held from the end of the last command, not its start.
        drive.hold(crate::sched::now_ns());
    }
    if passed.direction == Direction::FromDrive && !<Arch as UserMode>::copy_to_user(buffer, &moved)
    {
        return Err(Kernel::BadAddress.status(0));
    }
    let mut answer = [0u8; 8];
    answer[..4].copy_from_slice(&(moved.len() as u32).to_le_bytes());
    answer[4..7].copy_from_slice(&sense);
    if <Arch as UserMode>::copy_to_user(argument + 40, &answer) {
        Ok(())
    } else {
        Err(Kernel::BadAddress.status(0))
    }
}

/// REREAD_PARTITIONS on an optical drive a program burned (ADR 0449): the
/// hold ends, and the drive's thread looks at the disc afresh, so that a
/// disc of data burned is in `/devices` when this returns, for the next
/// program that opens the drive.
fn released(device: &DeviceRef) -> Result<(), Status> {
    let drive = optical_drive(device).ok_or(Kernel::InvalidArgument.status(0))?;
    drive.release();
    drive.look().map_err(block_status)
}

/// The optical drive `device` is, if it is one and a program writing its
/// disc holds it (ADR 0449).
fn held(device: &DeviceRef) -> Option<removable::DriveRef> {
    optical_drive(device).filter(|drive| drive.is_held(crate::sched::now_ns()))
}

/// The floppy drive `device` is, if it is one, empty or not.
fn floppy_drive(device: &DeviceRef) -> Option<removable::DriveRef> {
    let name = name_of(device)?;
    removable::find(name.as_str()).filter(|drive| drive.kind() == removable::Kind::Floppy)
}

/// REREAD_PARTITIONS on a floppy drive: a floppy disk has no partition
/// table, and the drive is never polled, so its driver's thread looks for
/// a disk put in or taken out (ADR 0435). A disk found is in `/devices`
/// when this returns.
fn look(device: &DeviceRef) -> Result<(), Status> {
    let drive = floppy_drive(device).ok_or(Kernel::InvalidArgument.status(0))?;
    drive.look().map_err(block_status)
}

/// FORMAT_TRACK: formats the track of the disk in the floppy drive
/// `device` is that the caller's `argument` names, through the drive's
/// driver's thread (ADR 0436). Refused with `in_use` while the drive is
/// in use, and `not_supported` on a device that is not a floppy drive.
fn format_track(device: &DeviceRef, argument: u64) -> Result<(), Status> {
    use self::removable::{FormatError, Track};
    let mut bytes = [0u8; request::FORMAT_SIZE as usize];
    if !<Arch as UserMode>::copy_from_user(&mut bytes, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    let (words, _) = bytes.as_chunks::<4>();
    let [sectors, cylinder, head] = [0, 1, 2].map(|at| u32::from_le_bytes(words[at]));
    let drive = floppy_drive(device).ok_or(Kernel::NotSupported.status(0))?;
    let name = name_of(device).ok_or(Kernel::NotSupported.status(0))?;
    if in_use(name.as_str()) {
        return Err(FileError::InUse.status(0));
    }
    drive.format(Track { sectors, cylinder, head }).map_err(|err| match err {
        FormatError::NoDisk => FileError::NoDevice.status(0),
        FormatError::WriteProtected => FileError::ReadOnly.status(0),
        FormatError::Unsupported => Kernel::NotSupported.status(0),
        FormatError::OutOfRange => Kernel::InvalidArgument.status(1),
        FormatError::Failed => FileError::Io.status(0),
    })
}

/// EJECT: ejects the medium of the drive `device` is (ADR 0430), through
/// its driver's thread, which empties the drive. Refused with `in_use`
/// while the drive, a partition of it or a volume unlocked on them is in
/// use, `invalid_argument` on a partition (or a medium's device that is
/// no longer in the drive), and `not_supported` on a disk whose medium
/// does not come and go. A drive held while its disc is burned is in use
/// but to a caller with the write right (`may_write`).
fn eject(device: &DeviceRef, may_write: bool) -> Result<(), Status> {
    let mut found = None;
    for_each(|entry| {
        if Arc::ptr_eq(&entry.device, device) {
            found = Some((entry.name.clone(), entry.place.is_none()));
        }
    });
    let Some((name, true)) = found else { return Err(Kernel::InvalidArgument.status(0)) };
    let Some(drive) = removable::find(name.as_str()) else {
        return Err(Kernel::NotSupported.status(0));
    };
    // A disc being burned is in use too (ADR 0449), but to a program with
    // the write right, as the one burning it has: the hold ends, and the
    // disc comes out.
    let held = drive.is_held(crate::sched::now_ns());
    if in_use(name.as_str()) || (held && !may_write) {
        return Err(FileError::InUse.status(0));
    }
    if held {
        drive.release();
    }
    drive.eject().map_err(block_status)
}

/// UNLOCK: unlocks the BitLocker volume on `device` with the method and
/// key at the caller's `argument`, and registers it unlocked, as a device
/// of its own named after `device`'s (ADR 0240).
#[inline(never)]
fn unlock(device: &DeviceRef, argument: u64, may_write: bool) -> Result<(), Status> {
    use radix_bitlocker::cipher::Method;
    use radix_bitlocker::device::{OpenError, Unlocked};
    use radix_block::BlockDevice;

    const _: () = assert!(request::UNLOCK_SIZE == 72);
    let mut asked = zeroize::Zeroizing::new([0u8; request::UNLOCK_SIZE as usize]);
    if !<Arch as UserMode>::copy_from_user(&mut *asked, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    let word =
        |at: usize| u32::from_le_bytes([asked[at], asked[at + 1], asked[at + 2], asked[at + 3]]);
    let (method, flags) = (word(0), word(4));
    if flags & !request::UNLOCK_READ_ONLY != 0 {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let read_only = flags & request::UNLOCK_READ_ONLY != 0;
    if !read_only && !may_write {
        return Err(Kernel::MissingRights.status(0));
    }
    let Some(found) = u16::try_from(method).ok().and_then(Method::from_number) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    let Some(name) = name_of(device) else { return Err(Kernel::InvalidArgument.status(0)) };
    let mut unlocked_name = Name::new();
    if write!(unlocked_name, "{name}{UNLOCKED}").is_err() || name.as_str().ends_with(UNLOCKED) {
        return Err(Kernel::NotSupported.status(0));
    }
    if for_each_find(|entry| entry.name.as_str() == unlocked_name.as_str()) {
        return Err(FileError::InUse.status(0));
    }
    let key = &asked[8..8 + found.key_bytes()];
    let unlocked =
        Unlocked::open(device.clone(), found.number(), key, read_only).map_err(|err| {
            use radix_bitlocker::Error;
            match err {
                OpenError::BitLocker(Error::NotBitLocker) => FileError::UnknownFilesystem.status(0),
                OpenError::BitLocker(Error::NotSupported) => Kernel::NotSupported.status(0),
                OpenError::BitLocker(Error::Damaged) => FileError::Corrupt.status(0),
                OpenError::BitLocker(Error::WrongKey | Error::NoProtector) => {
                    Kernel::InvalidArgument.status(1)
                }
                OpenError::Device(err) => block_status(err),
            }
        })?;
    let partly = !unlocked.layout().whole();
    let ro = unlocked.info().read_only;
    let size = unlocked.info().sectors * radix_block::SECTOR;
    let device: DeviceRef =
        radix_vfs::mem::arc(unlocked).map_err(|_| Kernel::NoMemory.status(0))?;
    info!(
        "Disk: {unlocked_name}: the BitLocker volume on {name} unlocked, {}, {}{}",
        found.name(),
        Size(size),
        match (partly, ro) {
            (true, _) => ", read-only: Windows is still encrypting or decrypting it",
            (false, true) => ", read-only",
            (false, false) => "",
        }
    );
    register(Entry { name: unlocked_name, device, place: None, transport: None, ident: None });
    Ok(())
}

/// Whether `f` holds for a disk or partition there is.
fn for_each_find(mut f: impl FnMut(&Entry) -> bool) -> bool {
    let disks = DISKS.lock();
    disks.iter().flatten().any(|listed| f(&listed.entry))
}

const _: () = assert!(request::HEALTH_SIZE == 8 + 1024);

/// GET_HEALTH: writes what `device` says of its health to the caller's
/// `argument`, its kind and flags, then 1,024 bytes of its record.
fn health(device: &DeviceRef, argument: u64) -> Result<(), Status> {
    let mut page = radix_block::mem::CachePage::new().map_err(|_| Kernel::NoMemory.status(0))?;
    let (kind, flags) = match device.health(&mut page).map_err(block_status)? {
        Health::Ata => (request::HEALTH_ATA, 0),
        Health::AtaOff => {
            page.bytes_mut()[..1024].fill(0);
            (request::HEALTH_ATA, request::HEALTH_SMART_OFF)
        }
        Health::Nvme => {
            // Its temperature limits are at 512 to 515.
            page.bytes_mut()[516..1024].fill(0);
            (request::HEALTH_NVME, 0)
        }
        // The record is its entries, which the page holds as they are.
        Health::Scsi => (request::HEALTH_SCSI, 0),
        // A disk in standby is not woken to be read.
        Health::Asleep => return Err(Kernel::WouldBlock.status(0)),
    };
    let mut head = [0u8; 8];
    head[..4].copy_from_slice(&kind.to_le_bytes());
    head[4..].copy_from_slice(&flags.to_le_bytes());
    let record = argument.checked_add(head.len() as u64);
    let copied = record.is_some_and(|record| {
        <Arch as UserMode>::copy_to_user(argument, &head)
            && <Arch as UserMode>::copy_to_user(record, &page.bytes()[..1024])
    });
    if copied { Ok(()) } else { Err(Kernel::BadAddress.status(0)) }
}

const _: () = assert!(request::SELF_TEST_SIZE == 16 + 512);

/// What SELF_TEST writes before a disk's log: its kind of record, whether
/// a test runs and how much of it is left in percent, and the minutes a
/// short and an extended one take.
fn self_test_head(kind: u32, running: bool, percent_left: u8, minutes: (u16, u16)) -> [u8; 16] {
    let mut head = [0u8; 16];
    head[..4].copy_from_slice(&kind.to_le_bytes());
    head[4] = u8::from(running);
    head[5] = percent_left;
    head[6..8].copy_from_slice(&minutes.0.to_le_bytes());
    head[8..10].copy_from_slice(&minutes.1.to_le_bytes());
    head
}

/// SELF_TEST: starts or aborts `device`'s self-test as the caller's
/// `argument` asks, if it may write (`may_write`), and writes back over
/// it how the test goes and the disk's log of its tests.
fn self_test(device: &DeviceRef, argument: u64, may_write: bool) -> Result<(), Status> {
    let mut action = [0u8; 4];
    if !<Arch as UserMode>::copy_from_user(&mut action, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    let test = match u32::from_le_bytes(action) {
        request::SELF_TEST_STATUS => SelfTest::Status,
        request::SELF_TEST_SHORT => SelfTest::Short,
        request::SELF_TEST_EXTENDED => SelfTest::Extended,
        request::SELF_TEST_ABORT => SelfTest::Abort,
        _ => return Err(Kernel::InvalidArgument.status(0)),
    };
    if test != SelfTest::Status && !may_write {
        return Err(Kernel::MissingRights.status(0));
    }
    let mut page = radix_block::mem::CachePage::new().map_err(|_| Kernel::NoMemory.status(0))?;
    let state = device.self_test(test, &mut page).map_err(block_status)?;
    let kind = match state.kind {
        Health::Nvme => request::HEALTH_NVME,
        Health::Scsi => request::HEALTH_SCSI,
        Health::Ata | Health::AtaOff | Health::Asleep => request::HEALTH_ATA,
    };
    let head = self_test_head(kind, state.running, state.percent_left, state.minutes);
    let log = argument.checked_add(head.len() as u64);
    let copied = log.is_some_and(|log| {
        <Arch as UserMode>::copy_to_user(argument, &head)
            && <Arch as UserMode>::copy_to_user(log, &page.bytes()[..512])
    });
    if copied { Ok(()) } else { Err(Kernel::BadAddress.status(0)) }
}

/// The status of a block layer error.
fn block_status(err: radix_block::Error) -> Status {
    match err {
        radix_block::Error::Unsupported => Kernel::NotSupported.status(0),
        radix_block::Error::OutOfRange => Kernel::InvalidArgument.status(1),
        radix_block::Error::NoMemory => Kernel::NoMemory.status(0),
        radix_block::Error::ReadOnly => FileError::ReadOnly.status(0),
        radix_block::Error::Io => FileError::Io.status(0),
    }
}
