// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/raid` (ADR 0664): the RAID controllers the kernel drives
//! ([`disk::megaraid`](megaraid)), a directory each, `0` first in PCI
//! order, which `storage raid`, diskhealth(8), `hardware check`,
//! metricsd(8) and the web console read (radix-sysfs(5) holds the
//! formats).
//!
//! Each has `controller` (key lines: what it is, what it can make, its
//! counts, and whether its firmware runs now), `volumes`, `disks` and
//! `foreign` (a record line each), `battery` while it has one to keep its
//! cache, `patrol` where it tells of its patrol reads, and `events`, the
//! last 256 it told of, oldest first. These are the controller's answers
//! the last time it was asked, which its thread does after each burst of
//! events and every 30 seconds while a task runs, so reading them never
//! waits on it.
//!
//! The rest do, and are root's alone. `health/<device id>` and
//! `test/<device id>`, for each physical disk, ask the disk each time they
//! are opened, through the controller: for its SMART data or log pages,
//! the 1,032 bytes GET_HEALTH writes, and for how its self-tests go, the
//! 528 bytes SELF_TEST writes (radix-block(2)). They fail to open
//! (ENOTSUP) for a disk that keeps no record or runs no test. `control`
//! takes a change (ADR 0670): each write is one request, which ends when
//! the controller has made it or the write fails; the handle then reads
//! how it went, and no other handle does.

use alloc::vec::Vec;
use core::any::Any;
use core::fmt::Write;

use radix_klog::TextBuf;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::Mutex;
use radix_vfs::synthetic::{FixedDir, ListedDir, Listing, read_bytes};
use radix_vfs::{Access, Error, In, Kind, Node, NodeRef, Out, Result, Stat, Text, mem, next_id};

use super::super::disk::megaraid::{self, Adapter, HEALTH_SIZE, LINE, TEST_SIZE};
use super::value;

/// Adds `raid` to `root`, when a controller is there.
pub(super) fn add(root: &FixedDir) -> Result<()> {
    if megaraid::count() == 0 {
        return Ok(());
    }
    let controllers: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Controllers)?;
    root.add("raid", ListedDir::make(next_id(), controllers)?)
}

/// A number as a name.
fn number(n: usize) -> TextBuf<8> {
    let mut text = TextBuf::new();
    let _ = write!(text, "{n}");
    text
}

/// `raid`: a directory for each controller set up.
struct Controllers;

impl Listing for Controllers {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for index in 0..megaraid::count() {
            if megaraid::adapter(index).is_some() && !f(number(index).as_str(), Kind::Directory) {
                return;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let index = (0..megaraid::count())
            .find(|&index| number(index).as_str() == name)
            .ok_or(Error::NotFound)?;
        let adapter = megaraid::adapter(index).ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        dir.add("controller", value(move |text| adapter.write_controller(text))?)?;
        dir.add("volumes", value(move |text| adapter.write_volumes(text))?)?;
        dir.add("disks", value(move |text| adapter.write_disks(text))?)?;
        if adapter.has_battery() {
            dir.add("battery", value(move |text| adapter.write_battery(text))?)?;
        }
        if adapter.has_patrol() {
            dir.add("patrol", value(move |text| adapter.write_patrol(text))?)?;
        }
        dir.add("foreign", value(move |text| adapter.write_foreign(text))?)?;
        dir.add("events", value(move |text| adapter.write_events(text))?)?;
        for (name, record) in [("health", Record::Health), ("test", Record::Tests)] {
            let disks: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Disks { adapter, record })?;
            dir.add(name, ListedDir::make(next_id(), disks)?)?;
        }
        dir.add("control", mem::arc(Control { id: next_id(), adapter })?)?;
        Ok(dir)
    }
}

/// What a physical disk is asked, for a file of its own.
#[derive(Clone, Copy)]
enum Record {
    /// What it says of its health.
    Health,
    /// How its self-tests go.
    Tests,
}

impl Record {
    /// The bytes of the answer.
    fn size(self) -> usize {
        match self {
            Record::Health => HEALTH_SIZE,
            Record::Tests => TEST_SIZE,
        }
    }

    /// Asks disk `device` of `adapter`. On the heap: a record in the frame,
    /// and a copy of it in the frame of whoever keeps it, would be over a
    /// stack frame's budget (ADR 0058).
    fn read(self, adapter: &Adapter, device: u16) -> Result<Vec<u8, Kmalloc>> {
        let mut bytes = zeroed(self.size())?;
        let out = bytes.as_mut_slice();
        match self {
            Record::Health => adapter.health(device, out.try_into().map_err(|_| Error::Io)?),
            Record::Tests => adapter.tests(device, out.try_into().map_err(|_| Error::Io)?),
        }?;
        Ok(bytes)
    }
}

/// `len` zeros on the heap.
fn zeroed(len: usize) -> Result<Vec<u8, Kmalloc>> {
    radix_mm::bytes::zeroed(len, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| Error::NoMemory)
}

/// What a file of a controller's says of itself: `size` bytes, as they
/// were at `taken`.
fn stat(id: u64, size: usize, taken: u64) -> Stat {
    Stat {
        kind: Kind::File,
        size: size as u64,
        allocated: 0,
        id,
        created: taken,
        modified: taken,
        accessed: taken,
        changed: taken,
        links: 1,
        device: 0,
    }
}

/// `health` or `test`: a file for each physical disk of a controller, by
/// its device ID.
struct Disks {
    adapter: &'static Adapter,
    record: Record,
}

impl Listing for Disks {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        self.adapter.disk_ids(|id| f(number(usize::from(id)).as_str(), Kind::File));
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let mut device = None;
        self.adapter.disk_ids(|id| {
            if number(usize::from(id)).as_str() == name {
                device = Some(id);
            }
            device.is_none()
        });
        let device = device.ok_or(Error::NotFound)?;
        let Disks { adapter, record } = *self;
        Ok(mem::arc(DiskFile { id: next_id(), adapter, record, device })?)
    }
}

/// `health/<device id>` or `test/<device id>`: asks the disk when opened.
struct DiskFile {
    id: u64,
    adapter: &'static Adapter,
    record: Record,
    device: u16,
}

impl Node for DiskFile {
    fn access(&self) -> Access {
        // Each open sends the disk commands: root's alone.
        Access { owner: 0, group: 0, mode: 0o400 }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn stat(&self) -> Stat {
        stat(self.id, self.record.size(), 0)
    }

    fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
        let bytes = self.record.read(self.adapter, self.device)?;
        Ok(Some(mem::arc(Answered { id: self.id, bytes, taken: radix_vfs::now() })?))
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        // Read without a handle (no `open` first): asked now.
        read_bytes(&self.record.read(self.adapter, self.device)?, offset, out)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A disk's record as one handle read it.
struct Answered {
    id: u64,
    bytes: Vec<u8, Kmalloc>,
    taken: u64,
}

impl Node for Answered {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o400 }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn stat(&self) -> Stat {
        stat(self.id, self.bytes.len(), self.taken)
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        read_bytes(&self.bytes, offset, out)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Whether `control` may be cut to `size` bytes: to none, as a shell's `>`
/// asks, and it is done at once, for it holds nothing of its own.
fn cut(size: u64) -> Result<()> {
    if size == 0 { Ok(()) } else { Err(Error::NotSupported) }
}

/// `control`: each open takes changes of its own.
struct Control {
    id: u64,
    adapter: &'static Adapter,
}

impl Node for Control {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o600 }
    }

    fn stat(&self) -> Stat {
        stat(self.id, 0, 0)
    }

    fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
        let Control { id, adapter } = *self;
        Ok(Some(mem::arc(Changes { id, adapter, answer: Mutex::new(Text::new()) })?))
    }

    fn read(&self, _offset: u64, _out: &mut dyn Out) -> Result<usize> {
        Ok(0)
    }

    fn set_size(&self, size: u64) -> Result<()> {
        cut(size)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `control` as one handle has it: how the last change it asked for went.
struct Changes {
    id: u64,
    adapter: &'static Adapter,
    answer: Mutex<Text>,
}

impl Node for Changes {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o600 }
    }

    fn stat(&self) -> Stat {
        stat(self.id, self.answer.lock().bytes().len(), radix_vfs::now())
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        read_bytes(self.answer.lock().bytes(), offset, out)
    }

    fn set_size(&self, size: u64) -> Result<()> {
        cut(size)
    }

    /// Makes the change that `data` asks for, a line, wherever it is
    /// written: a write has nowhere else to go.
    fn write(&self, _offset: u64, data: &dyn In) -> Result<usize> {
        // Its end of line is allowed, as `echo` writes it.
        let len = data.len();
        if len > LINE + 1 {
            return Err(Error::InvalidArgument);
        }
        let mut line = zeroed(len)?;
        data.get(0, &mut line)?;
        let mut answer = Text::new();
        let line = line.strip_suffix(b"\n").unwrap_or(&line);
        let done = self.adapter.change(line, &mut answer);
        *self.answer.lock() = answer;
        done.map(|()| len)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
