// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/device_changes` (ADR 0821, radix-sysfs(5)): how many times
//! the devices the kernel shows have changed, which a service waits on
//! in place of looking at them again and again.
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

use core::any::Any;
use core::fmt::Write;
use core::sync::atomic::{AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_klog::TextBuf;
use radix_vfs::{Access, In, Kind, Node, NodeRef, Out, Stat};

use super::FileObject;
use crate::user::posix::poll::{self, Polled};

/// How many times the devices changed since boot.
static COUNT: AtomicU64 = AtomicU64::new(0);
pub static POLLED: Polled = Polled::new();

/// The node, numbered as its id. A character device, so that an open of
/// it is told from an open of a plain file without asking every file of
/// `/kernel` what it is.
pub struct DeviceChanges(pub u64);

impl Node for DeviceChanges {
    // Everyone's to read: it says only that something changed, which
    // `/kernel/block` and `/kernel/bus/usb/devices` show everyone already.
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o444 }
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: Kind::CharDevice,
            size: 0,
            allocated: 0,
            id: self.0,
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

    // Reads come through [`read`], with the description.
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
    radix_vfs::downcast::<DeviceChanges>(&**node).is_some()
}

/// The devices changed: counted, and those who poll the file look again.
/// Called once what changed is in place, so that whoever wakes finds it.
/// It takes no lock a caller could hold, and waits for nothing.
pub fn changed() {
    // Sequentially consistent, as the pollers' loads are ([`events`]),
    // which is the order `changed_by_rmw` asks for.
    COUNT.fetch_add(1, Ordering::SeqCst);
    POLLED.changed_by_rmw();
}

/// What a description's offset holds for the count `count` read: one
/// more, so that 0, which a new description has, is no count.
fn remembered(count: u64) -> u64 {
    count.wrapping_add(1)
}

/// Reads the count into `out` as a line, if it is not the one `file`
/// read last; nothing if it is. Never waits. Fails with invalid_argument
/// if `out` cannot hold the line.
pub fn read(file: &FileObject, out: &mut dyn Out) -> Result<usize, Status> {
    let mut seen = file.offset.lock();
    let count = COUNT.load(Ordering::SeqCst);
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

/// What `poll` finds on `file`: readable while the count is not the one
/// it read last.
pub fn events(file: &FileObject) -> u16 {
    // Waits for a read in progress, which never waits for a change, and
    // so finds what the read left: a look that gave up on the lock would
    // call the file unreadable though the count had moved, and nothing
    // would wake its thread again.
    let seen = file.offset.lock();
    if *seen == remembered(COUNT.load(Ordering::SeqCst)) { 0 } else { poll::READABLE }
}
