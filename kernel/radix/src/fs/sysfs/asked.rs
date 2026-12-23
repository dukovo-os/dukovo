// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file whose bytes a device gives when the file is opened: a disk's
//! health behind a RAID controller, or what a module in a card's cage says
//! of itself. Each open has its own answer, however long it is read; and as
//! each keeps the device busy, the file is root's alone.

use alloc::vec::Vec;
use core::any::Any;

use radix_mm::Kmalloc;
use radix_vfs::mem::{self, KBox};
use radix_vfs::synthetic::read_bytes;
use radix_vfs::{Access, Kind, Node, NodeRef, Out, Result, Stat, next_id};

/// Asks the device.
type Ask = dyn Fn() -> Result<Vec<u8, Kmalloc>> + Send + Sync;

/// A file of what `ask` gives, about `size` bytes.
pub(super) fn asked(
    size: usize,
    ask: impl Fn() -> Result<Vec<u8, Kmalloc>> + Send + Sync + 'static,
) -> Result<NodeRef> {
    let ask: KBox<Ask> = mem::boxed(ask)?;
    Ok(mem::arc(Asked { id: next_id(), size, ask })?)
}

/// What the file `id` says of itself: `size` bytes, as they were at `taken`.
pub(super) fn stat(id: u64, size: usize, taken: u64) -> Stat {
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

/// Root's alone, to read.
const ROOTS: Access = Access { owner: 0, group: 0, mode: 0o400 };

/// The file.
struct Asked {
    id: u64,
    size: usize,
    ask: KBox<Ask>,
}

impl Node for Asked {
    fn access(&self) -> Access {
        ROOTS
    }

    fn read_only(&self) -> bool {
        true
    }

    fn stat(&self) -> Stat {
        stat(self.id, self.size, 0)
    }

    fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
        let bytes = (self.ask)()?;
        Ok(Some(mem::arc(Answered { id: self.id, bytes, taken: radix_vfs::now() })?))
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        // Read without a handle (no `open` first): asked now.
        read_bytes(&(self.ask)()?, offset, out)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The file, as one handle has it.
struct Answered {
    id: u64,
    bytes: Vec<u8, Kmalloc>,
    taken: u64,
}

impl Node for Answered {
    fn access(&self) -> Access {
        ROOTS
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
