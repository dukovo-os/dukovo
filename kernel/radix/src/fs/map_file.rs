// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files `/proc/<n>/uid_map`, `/proc/<n>/gid_map` and
//! `/proc/<n>/setgroups` (ADR 0639): what a Linux program reads to see the
//! ids of a user namespace, and writes to set the ones of a namespace it
//! made with `unshare(CLONE_NEWUSER)`.
//!
//! The file is of the map its process was in when it was opened, as Linux's
//! `seq_file` keeps the namespace. A read shows Linux's text for the map's
//! ranges ([`radix_linux::idmap::text`]), and for the machine's the one
//! line Linux's initial namespace has. A write parses the text as Linux's
//! `map_write` does ([`radix_linux::idmap::parse`]) and sets the map's
//! ranges once ([`crate::user::users::set_ranges`]), by the rules of the
//! writer, the process whose call it is, and of the process that opened the
//! file; `setgroups` takes `allow` or `deny`. The Linux table finds them for the opens of its links
//! (`crate::user::linux::namespaces`).

use core::any::Any;
use core::fmt::{self, Write};

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_abi::process::PipeFlags;
use radix_linux::errno::{ENOMEM, EPERM};
use radix_linux::idmap::{self, EXTENTS_MAX, Extent, WRITE_MAX};
use radix_linux::magic::MapFile;
use radix_vfs::{Access, Error, In, Kind, Node, NodeRef, Out, Result, Stat, mem};

use super::own_file;
use crate::sched;
use crate::user::UserRef;
use crate::user::credentials::CredentialsRef;
use crate::user::users::{self, UserMapRef, Which};

/// A map file's node.
pub struct MapFileNode {
    /// What `stat` shows as its number.
    id: u64,
    /// Which of the three it is.
    which: MapFile,
    /// The map it is of: `None` for the machine's.
    map: Option<UserMapRef>,
    /// The credentials of the process that opened it, as they were then,
    /// Linux's `f_cred`: the ids a read shows outside the map are the ones
    /// its map numbers them by (`seq_user_ns`), and a write asks for its
    /// capabilities as well as the writer's (`file_ns_capable`).
    opener: CredentialsRef,
}

/// Text in kernel memory that grows as it is written, or fails.
struct Text(mem::KVec<u8>);

impl Write for Text {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0.try_reserve(s.len()).map_err(|_| fmt::Error)?;
        for &byte in s.as_bytes() {
            let _ = self.0.push_within_capacity(byte);
        }
        Ok(())
    }
}

impl MapFileNode {
    /// The map the process that opened it was in.
    fn reader(&self) -> Option<&UserMapRef> {
        self.opener.inside.as_ref().map(|inside| &inside.map)
    }

    /// The text a read of it shows.
    fn text(&self) -> Result<mem::KVec<u8>> {
        let mut text = Text(mem::vec());
        let shown = match (self.which, &self.map) {
            // The machine's own: every id, as itself.
            (MapFile::Uid | MapFile::Gid, None) => {
                idmap::text(&[Extent { inside: 0, outside: 0, count: u32::MAX }], &mut text)
            }
            (MapFile::Uid, Some(map)) => {
                let seen = users::seen(map, Which::Users, self.reader());
                lines(&seen.map_err(|_| Error::NoMemory)?, &mut text)
            }
            (MapFile::Gid, Some(map)) => {
                let seen = users::seen(map, Which::Groups, self.reader());
                lines(&seen.map_err(|_| Error::NoMemory)?, &mut text)
            }
            (MapFile::Setgroups, map) => {
                let allowed = !map.as_ref().is_some_and(|map| map.setgroups_denied());
                text.write_str(idmap::setgroups_text(allowed))
            }
        };
        shown.map_err(|_| Error::NoMemory)?;
        Ok(text.0)
    }
}

/// Writes `lines`.
fn lines(lines: &[Extent], text: &mut Text) -> fmt::Result {
    idmap::text(lines, text)
}

/// The error of the call that the errno of a write to a map stands for.
fn refused(errno: i32) -> Error {
    match errno {
        EPERM => Error::NotPermitted,
        ENOMEM => Error::NoMemory,
        _ => Error::InvalidArgument,
    }
}

impl Node for MapFileNode {
    fn stat(&self) -> Stat {
        // A regular file, as /proc's are, whose size is not known until it
        // is read.
        Stat { kind: Kind::File, ..own_file::stat(self.id) }
    }

    fn access(&self) -> Access {
        // As Linux gives them: the owner may write.
        Access { owner: 0, group: 0, mode: 0o644 }
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        let text = self.text()?;
        let from = usize::try_from(offset).unwrap_or(usize::MAX).min(text.len());
        let fit = (text.len() - from).min(out.len());
        out.put(0, &text[from..from + fit])?;
        Ok(fit)
    }

    fn write(&self, offset: u64, data: &dyn In) -> Result<usize> {
        let len = data.len();
        let limit = match self.which {
            MapFile::Setgroups => idmap::SETGROUPS_WRITE_MAX,
            _ => WRITE_MAX,
        };
        // Linux takes a write at the start of the file, of less than a page
        // (and of fewer than 8 bytes to `setgroups`).
        if offset != 0 || len > limit {
            return Err(Error::InvalidArgument);
        }
        let heap = radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP);
        let mut bytes = radix_mm::bytes::zeroed(len, heap).map_err(|_| Error::NoMemory)?;
        data.get(0, &mut bytes)?;
        let thread = sched::running().ok_or(Error::NotPermitted)?;
        let writer = thread.user().ok_or(Error::NotPermitted)?.process.credentials();
        let Some(map) = &self.map else { return Err(Error::NotPermitted) };
        match self.which {
            MapFile::Setgroups => {
                let allow = idmap::parse_setgroups(&bytes).map_err(refused)?;
                users::set_setgroups(map, allow).map_err(refused)?;
            }
            MapFile::Uid | MapFile::Gid => {
                let which = if self.which == MapFile::Uid { Which::Users } else { Which::Groups };
                users::writable(&writer, map, which).map_err(refused)?;
                users::writable(&self.opener, map, which).map_err(refused)?;
                // The lines go on the heap: 340 of them are over a frame's
                // budget (ADR 0058).
                let mut lines: mem::KVec<Extent> =
                    mem::vec_with_capacity(EXTENTS_MAX).map_err(|_| Error::NoMemory)?;
                for _ in 0..EXTENTS_MAX {
                    mem::push(&mut lines, Extent::default()).map_err(|_| Error::NoMemory)?;
                }
                let table: &mut [Extent; EXTENTS_MAX] =
                    (&mut lines[..]).try_into().map_err(|_| Error::InvalidArgument)?;
                let count = idmap::parse(&bytes, table).map_err(refused)?;
                users::set_ranges(&writer, &self.opener, map, which, &lines[..count])
                    .map_err(refused)?;
            }
        }
        Ok(len)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Makes the file `which` of the map `map` (`None` for the machine's) in
/// `user`'s slot `to`, closed by `exec` if `close_on_exec`.
///
/// # Errors
///
/// no_memory, and the slot's status if the file cannot go there.
pub fn make(
    user: &UserRef,
    which: MapFile,
    map: Option<UserMapRef>,
    to: u32,
    close_on_exec: bool,
) -> core::result::Result<(), Status> {
    let id = crate::user::memberships::next_id();
    let opener = user.process.credentials();
    let node: NodeRef =
        mem::arc(MapFileNode { id, which, map, opener }).map_err(|_| Kernel::NoMemory.status(0))?;
    let flags = if close_on_exec { PipeFlags::CLOSE_ON_EXEC } else { PipeFlags::NONE };
    own_file::install(user, node, to, flags)
}
