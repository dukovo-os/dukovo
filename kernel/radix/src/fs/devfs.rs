// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/devices`: the devices.
//!
//! One tree of device nodes, which every `dev` mount shows: `null`,
//! `zero`, since Phase 18 `full`, `random` and `urandom` (both the
//! kernel's generator, which never blocks once seeded at boot), each with
//! Linux's device number, a block device for each disk and
//! partition `disk` finds, the terminals (Phase 8, `tty`): `ptmx`, `tty`
//! and `pts/N`, since Phase 9 the kernel log (`kmsg`) and the keyboards
//! (`kbd`, from `keyboard`),
//! since Phase 11a the pointers (`mouse`, from `mouse`), since Phase 13f
//! the connections of filesystems that programs serve (`fuse`, from
//! `fuse`), and since Phase 14 `disk`, a link to `/system/live/disk`,
//! where volumed(8) and the disk tools keep the links to disks by label
//! and UUID (ADR 0303), as udev keeps Linux's in `/dev/disk`. Programs
//! make and remove nothing in it; only the kernel adds devices, `pts/N`
//! comes and goes with its pseudo-terminal, a USB disk and its
//! partitions with the disk (Phase 11b), and a USB serial port's
//! terminal, `ttyACM0` or `ttyUSB0` and on, with the port (Phase 11g).
//! Since Phase 14b, `audio` holds the sound outputs (ADR 0320, from
//! `crate::audio`), which come with their devices; since Phase 14 PR 8,
//! a virtio console's ports are terminals, `vport0p1` and on, and
//! `virtio-ports` links each named one by its name (ADR 0327, from
//! `crate::vports`), as udev links Linux's. Since Phase 16, `shm` is
//! where Spark mounts the memory filesystem of `shm_open` and System V
//! IPC (ADR 0490), as Linux's `/dev/shm`, `crashdump` holds the crash
//! dump the previous boot left (ADR 0483, from `crashdump`), and `crashes`
//! the records of programs that crashed (ADR 0530, from `crashes`). Since
//! Phase 20, `display` holds the display layer's files (ADR 0700, from
//! `crate::display`), which took the place of Phase 9's `fb0`, `backlight`
//! holds the laptop panel's backlight (Phase 22, ADR 1135, from
//! `crate::backlight`), and
//! `memory` holds `new`, whose every open makes a memory file with no
//! name (ADR 0851, from `shm`): in a folder of its own, so that a view is
//! given the folder and each open through it is a new one.

use radix_block::DeviceRef;
use radix_klog::{error, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::Once;
use radix_vfs::synthetic::{
    BlockNode, FixedDir, Full, Link, ListedDir, Listing, Null, Random, SyntheticFs, Zero,
};
use radix_vfs::{FsKind, FsRef, KArc, Kind, Node, NodeRef, Result, mem, next_id};

use super::disk;

static ROOT: Once<KArc<FixedDir>> = Once::new();
/// `virtio-ports`: the links to the named virtio console ports.
static PORTS: Once<KArc<FixedDir>> = Once::new();
/// `keys`: the smart card readers and the security keys (ADR 0988), in a
/// folder that the one service which speaks to them is given whole.
static KEYS: Once<KArc<FixedDir>> = Once::new();

/// Where `/devices/disk` leads: a folder of memory that programs write,
/// as the kernel's tree is not.
const DISK_LINKS: &str = "/system/live/disk";

/// Makes the tree with its character devices.
pub fn init() {
    let made = (|| -> Result<KArc<FixedDir>> {
        let root = FixedDir::new(next_id())?;
        let null: NodeRef = mem::arc(Null(next_id()))?;
        root.add("null", null)?;
        let zero: NodeRef = mem::arc(Zero(next_id()))?;
        root.add("zero", zero)?;
        let full: NodeRef = mem::arc(Full(next_id()))?;
        root.add("full", full)?;
        for (name, minor) in [("random", 8), ("urandom", 9)] {
            let random: NodeRef = mem::arc(Random {
                id: next_id(),
                device: radix_vfs::device_number(1, minor),
                fill: crate::user::random::fill,
                mix: radix_random::mix,
            })?;
            root.add(name, random)?;
        }
        let kmsg: NodeRef = mem::arc(super::kmsg::Kmsg(next_id()))?;
        root.add("kmsg", kmsg)?;
        root.add("kbd", crate::input::keyboard_node()?)?;
        root.add("mouse", crate::input::mouse_node()?)?;
        let input: NodeRef = crate::input::dir()?;
        root.add("input", input)?;
        let fuse: NodeRef = mem::arc(super::fuse::Fuse(next_id()))?;
        root.add("fuse", fuse)?;
        let crashdump: NodeRef = mem::arc(super::crashdump::CrashDump(next_id()))?;
        root.add("crashdump", crashdump)?;
        let crashes: NodeRef = mem::arc(super::crashes::Crashes(next_id()))?;
        root.add("crashes", crashes)?;
        root.add("disk", Link::make(next_id(), DISK_LINKS)?)?;
        let audio: NodeRef = crate::audio::dir()?;
        root.add("audio", audio)?;
        let display: NodeRef = crate::display::dir()?;
        root.add("display", display)?;
        let backlight: NodeRef = crate::backlight::dir()?;
        root.add("backlight", backlight)?;
        // Where Spark mounts the memory filesystem (ADR 0490).
        root.add_dir("shm", next_id())?;
        let memory = root.add_dir("memory", next_id())?;
        let new: NodeRef = mem::arc(super::shm::New(next_id()))?;
        memory.add("new", new)?;
        let ports = FixedDir::new(next_id())?;
        let node: NodeRef = ports.clone();
        root.add("virtio-ports", node)?;
        let _ = PORTS.set(ports);
        let keys = FixedDir::new(next_id())?;
        let node: NodeRef = keys.clone();
        root.add("keys", node)?;
        let _ = KEYS.set(keys);
        super::tty::init(&root)?;
        Ok(root)
    })();
    match made {
        Ok(root) => {
            let _ = ROOT.set(root);
        }
        Err(err) => error!("Files: could not make /devices: {err}"),
    }
}

/// The character devices of the tree that a device node made elsewhere
/// opens, by Linux's numbers for them (ADR 0135).
const NUMBERS: [((u32, u32), &str); 9] = [
    ((1, 3), "null"),
    ((1, 5), "zero"),
    ((1, 7), "full"),
    ((1, 8), "random"),
    ((1, 9), "urandom"),
    ((1, 11), "kmsg"),
    ((5, 0), "tty"),
    ((5, 2), "ptmx"),
    ((10, 229), "fuse"),
];

/// The device a device node of `kind` that stands for device number
/// `device` opens: its node in the tree, if the tree has it.
pub fn by_number(kind: Kind, device: u64) -> Option<NodeRef> {
    let parts = radix_vfs::device_parts(device);
    let (_, name) = NUMBERS.iter().find(|(number, _)| *number == parts)?;
    if kind != Kind::CharDevice {
        return None;
    }
    ROOT.get()?.lookup(name).ok()
}

/// Adds the block device `device` as `name`.
pub fn add_block(name: &str, device: DeviceRef) {
    let Some(root) = ROOT.get() else { return };
    if let Err(err) = BlockNode::make(next_id(), device).and_then(|node| root.add(name, node)) {
        warn!("Files: could not add /devices/{name}: {err}");
    }
    // The disk is in the kernel's list by now, whose callers add it
    // there first: whoever looks finds both.
    super::device_changes::changed();
}

/// Takes the block device `name` away: its disk is gone.
pub fn remove_block(name: &str) {
    if let Some(root) = ROOT.get() {
        root.remove_entry(name);
    }
    super::device_changes::changed();
}

/// Adds the device `node` as `name`: a serial line's terminal.
pub fn add(name: &str, node: NodeRef) -> Result<()> {
    ROOT.get().ok_or(radix_vfs::Error::NoMemory)?.add(name, node)?;
    super::device_changes::changed();
    Ok(())
}

/// Links `virtio-ports/{name}` to `target`: a virtio console's port the
/// host named, its terminal at `../vport0p1` or another (ADR 0327).
pub fn add_port_link(name: &str, target: &str) -> Result<()> {
    let ports = PORTS.get().ok_or(radix_vfs::Error::NoMemory)?;
    ports.add(name, Link::make(next_id(), target)?)
}

/// Takes the link `virtio-ports/{name}` away: its port is gone.
pub fn remove_port_link(name: &str) {
    if let Some(ports) = PORTS.get() {
        ports.remove_entry(name);
    }
}

/// Takes the device `name` away.
pub fn remove(name: &str) {
    if let Some(root) = ROOT.get() {
        root.remove_entry(name);
    }
    super::device_changes::changed();
}

/// Adds `keys/{name}`: a smart card reader or a security key.
pub fn add_key(name: &str, node: NodeRef) -> Result<()> {
    KEYS.get().ok_or(radix_vfs::Error::NoMemory)?.add(name, node)?;
    super::device_changes::changed();
    Ok(())
}

/// Takes `keys/{name}` away.
pub fn remove_key(name: &str) {
    if let Some(keys) = KEYS.get() {
        keys.remove_entry(name);
    }
    super::device_changes::changed();
}

/// The tree as a filesystem, for a `dev` mount.
pub fn make() -> Result<FsRef> {
    let root: NodeRef = ROOT.get().ok_or(radix_vfs::Error::NoMemory)?.clone();
    SyntheticFs::make(FsKind::Dev, root)
}

/// The devices a `/devices` of one class shows besides those every
/// service has (ADR 0473).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Every disk and partition, and the `disk` link to their links:
    /// a `dev-disks` mount.
    Disks,
    /// The EFI system partitions alone: a `dev-efi-system` mount.
    EfiSystem,
}

/// What every `/devices` of a class has.
const EVERY_SERVICE: [&str; 4] = ["null", "zero", "random", "urandom"];

/// The tree as a filesystem with only `class`'s devices in it, and the
/// four every service has: the tree's own nodes, so that a disk plugged
/// in is there at once and goes when it is pulled out.
pub fn make_class(class: Class) -> Result<FsRef> {
    let listing: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(OfClass(class))?;
    SyntheticFs::make(FsKind::Dev, ListedDir::make(next_id(), listing)?)
}

/// The root of a `/devices` of one class.
struct OfClass(Class);

impl OfClass {
    /// Whether the tree's entry `name`, a node of `kind`, is in it, with
    /// `efi` saying whether a name is an EFI system partition's.
    fn has(&self, name: &str, kind: Kind, efi: impl Fn(&str) -> bool) -> bool {
        if EVERY_SERVICE.contains(&name) {
            return true;
        }
        match (self.0, kind) {
            (Class::Disks, Kind::BlockDevice) => true,
            (Class::Disks, Kind::Symlink) => name == "disk",
            (Class::EfiSystem, Kind::BlockDevice) => efi(name),
            _ => false,
        }
    }
}

/// Whether `name` is an EFI system partition's, by its table.
fn is_efi_system(name: &str) -> bool {
    let mut efi = false;
    disk::for_each(|entry| {
        if entry.name.as_str() == name {
            efi = entry.place.is_some_and(|place| place.kind.is_efi_system());
        }
    });
    efi
}

impl Listing for OfClass {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let Some(root) = ROOT.get() else { return };
        // The disk table is read first, apart: its lock is never taken
        // while the tree's is held.
        let mut efi: alloc::vec::Vec<disk::Name, Kmalloc> =
            alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        if self.0 == Class::EfiSystem {
            disk::for_each(|entry| {
                // Short of memory, the listing leaves one out; a lookup
                // by its name still finds it.
                if entry.place.is_some_and(|place| place.kind.is_efi_system())
                    && efi.try_reserve(1).is_ok()
                {
                    let _ = efi.push_within_capacity(entry.name.clone());
                }
            });
        }
        let is_efi = |name: &str| efi.iter().any(|kept| kept.as_str() == name);
        let _ = root.list(0, &mut |_, name, kind| !self.has(name, kind, is_efi) || f(name, kind));
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let root = ROOT.get().ok_or(radix_vfs::Error::NotFound)?;
        let node = root.lookup(name)?;
        if self.has(name, node.kind(), is_efi_system) {
            Ok(node)
        } else {
            Err(radix_vfs::Error::NotFound)
        }
    }
}
