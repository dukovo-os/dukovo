// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/device_changes` (ADR 0821, radix-sysfs(5)): how many times
//! the devices the kernel shows have changed, which a service waits on
//! in place of looking at them again and again; and
//! `/kernel/supply_changes` (ADR 1136), made from the same code: how many
//! times a power supply has changed (`crate::acpi::devices`,
//! `crate::ups`).
//!
//! One count for them all: a disk, a partition, a terminal or any other
//! file of `/devices` that came or went, a medium that went into a drive
//! or came out, a drive's eject button, a USB device or what the kernel
//! says of one, a sound output, and a filesystem that was mounted or
//! unmounted, which whoever keeps up with the disks keeps up with too.
//! The count says that something changed, never what: whoever waits
//! looks at what it cares for, as it did before on a timer, so nothing
//! it finds depends on the count being right about the kind of change.
//!
//! Each open of the file remembers the count it last read. A read gives
//! the count as a line if it is not the one remembered, and nothing if
//! it is, which is the end of the file to `cat`; `poll` finds the file
//! readable while a read would give a line. So a service reads the
//! count, looks at its devices, and polls: a change made at any moment
//! after the read leaves the file readable, and none is missed.
//!
//! Each of the two files has a [`Changes`] of its own: its count, and
//! the threads that poll it.

use core::any::Any;
use core::fmt::Write;
use core::sync::atomic::{AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_klog::TextBuf;
use radix_vfs::{Access, In, Kind, Node, NodeRef, Out, Stat, mem};

use super::FileObject;
use crate::user::posix::poll::{self, Polled};

/// A count of changes, and those who poll the file that shows it.
pub struct Changes {
    count: AtomicU64,
    polled: Polled,
}

/// How many times the devices changed since boot.
pub static DEVICES: Changes = Changes::new();
/// How many times a power supply changed since boot.
pub static SUPPLIES: Changes = Changes::new();

/// The node of one of the two files, numbered as its id. A character
/// device, so that an open of it is told from an open of a plain file
/// without asking every file of `/kernel` what it is.
pub struct ChangesFile {
    id: u64,
    supplies: bool,
}

impl ChangesFile {
    /// The node of `/kernel/device_changes` for `supplies` false, of
    /// `/kernel/supply_changes` for true.
    pub fn make(id: u64, supplies: bool) -> radix_vfs::Result<NodeRef> {
        Ok(mem::arc(ChangesFile { id, supplies })?)
    }
}

impl Node for ChangesFile {
    // Everyone's to read: it says only that something changed, which
    // `/kernel/block`, `/kernel/bus/usb/devices` and
    // `/kernel/class/power_supply` show everyone already.
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o444 }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: Kind::CharDevice,
            size: 0,
            allocated: 0,
            id: self.id,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    // Reads come through [`Changes::read`], with the description.
    fn read(&self, _offset: u64, _out: &mut dyn Out) -> radix_vfs::Result<usize> {
        Ok(0)
    }

    fn write(&self, _offset: u64, _data: &dyn In) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Whether `node` is `/kernel/device_changes`.
pub fn is_device_changes(node: &NodeRef) -> bool {
    radix_vfs::downcast::<ChangesFile>(&**node).is_some_and(|file| !file.supplies)
}

/// Whether `node` is `/kernel/supply_changes`.
pub fn is_supply_changes(node: &NodeRef) -> bool {
    radix_vfs::downcast::<ChangesFile>(&**node).is_some_and(|file| file.supplies)
}

/// The devices changed: counted, and those who poll the file look again.
/// Called once what changed is in place, so that whoever wakes finds it.
/// It takes no lock a caller could hold, and waits for nothing.
pub fn changed() {
    DEVICES.changed();
}

impl Changes {
    const fn new() -> Self {
        Changes { count: AtomicU64::new(0), polled: Polled::new() }
    }

    /// Counts a change, and wakes those who poll the file. Called once
    /// what changed is in place, so that whoever wakes finds it. It takes
    /// no lock a caller could hold, and waits for nothing.
    pub fn changed(&self) {
        // Sequentially consistent, as the pollers' loads are
        // ([`Changes::events`]), which is the order `changed_by_rmw` asks
        // for.
        self.count.fetch_add(1, Ordering::SeqCst);
        self.polled.changed_by_rmw();
    }

    /// Those who poll the file.
    pub fn polled(&self) -> &Polled {
        &self.polled
    }

    /// Reads the count into `out` as a line, if it is not the one `file`
    /// read last; nothing if it is. Never waits. Fails with
    /// invalid_argument if `out` cannot hold the line.
    pub fn read(&self, file: &FileObject, out: &mut dyn Out) -> Result<usize, Status> {
        let mut seen = file.offset.lock();
        let count = self.count.load(Ordering::SeqCst);
        if *seen == remembered(count) {
            return Ok(0);
        }
        // A u64 has 20 digits at most.
        let mut line = TextBuf::<24>::new();
        let _ = writeln!(line, "{count}");
        let bytes = line.as_str().as_bytes();
        if out.len() < bytes.len() {
            return Err(Kernel::InvalidArgument.status(0));
        }
        out.put(0, bytes).map_err(super::status)?;
        *seen = remembered(count);
        Ok(bytes.len())
    }

    /// What `poll` finds on `file`: readable while the count is not the
    /// one it read last.
    pub fn events(&self, file: &FileObject) -> u16 {
        // Waits for a read in progress, which never waits for a change,
        // and so finds what the read left: a look that gave up on the
        // lock would call the file unreadable though the count had moved,
        // and nothing would wake its thread again.
        let seen = file.offset.lock();
        if *seen == remembered(self.count.load(Ordering::SeqCst)) { 0 } else { poll::READABLE }
    }
}

/// What a description's offset holds for the count `count` read: one
/// more, so that 0, which a new description has, is no count.
fn remembered(count: u64) -> u64 {
    count.wrapping_add(1)
}
