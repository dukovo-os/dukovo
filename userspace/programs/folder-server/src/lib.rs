// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Serves folders that are elsewhere, on another computer or on a phone,
//! as files that every program reads and writes, through a connection of
//! `/devices/fuse` (ADR 1231).
//!
//! What reaches one such folder says how in [`Files`], with node numbers of
//! its own and plain results. This crate does the rest: [`Tree`] has the
//! folders above the places, as `/network/nas` is above `media` and
//! `photos`, and [`serve`] takes the kernel's requests, gives each to its
//! place and answers. Each place has a thread, so that a computer which
//! does not answer holds up nobody who looks at another.
//!
//! `smb mount` and `nfs mount` serve one place at the root of what they
//! mount ([`Tree::alone`]).

#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use fuser::{FileAttr, FileType, TimeOrNow};

mod ahead;
mod bound;
mod followers;
mod kept;
mod known;
mod links;
mod listing;
mod nodes;
mod paths;
mod place;
mod server;
mod tree;

pub use bound::ListingBound;
pub use followers::Followers;
pub use kept::Kept;
pub use known::{Known, Said};
pub use links::Links;
pub use paths::Paths;
pub use server::{Begins, next_connection, serve};
pub use tree::{PlaceId, Tree};

/// Linux's number of an error, as the kernel is told it.
pub type Errno = libc::c_int;

/// The number of a place's root among its nodes.
pub const ROOT: u64 = 1;

/// How long the kernel may keep what it was told of a file, unless its
/// place says otherwise: files elsewhere change under others too.
pub const KEEPS: Duration = Duration::from_secs(1);

/// Whom a request acts for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Who {
    /// The account's number.
    pub uid: u32,
    /// Its group's.
    pub gid: u32,
}

/// What of a file is to change.
#[derive(Clone, Copy, Debug, Default)]
pub struct Changes {
    /// Its permission bits.
    pub mode: Option<u32>,
    /// The account it belongs to.
    pub uid: Option<u32>,
    /// The group it belongs to.
    pub gid: Option<u32>,
    /// How long it is: it is cut off or filled up with zeros.
    pub size: Option<u64>,
    /// When it was last read.
    pub accessed: Option<TimeOrNow>,
    /// When it was last written.
    pub modified: Option<TimeOrNow>,
    /// The handle by which the change is made, if the kernel names one.
    pub handle: Option<u64>,
}

impl Changes {
    /// Whether nothing is to change.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mode.is_none()
            && self.uid.is_none()
            && self.gid.is_none()
            && self.size.is_none()
            && self.accessed.is_none()
            && self.modified.is_none()
    }
}

/// What is made that is no regular file. Devices never are (ADR 0226).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made<'a> {
    /// A folder.
    Folder,
    /// A symbolic link that leads there.
    Link(&'a OsStr),
    /// A FIFO.
    Fifo,
    /// The name of a socket.
    Socket,
}

/// A name in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The name.
    pub name: OsString,
    /// What it is the name of.
    pub kind: FileType,
}

/// The room a place has: sizes in blocks of `block` bytes, 0 where it does
/// not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Space {
    /// The size of a block.
    pub block: u32,
    /// How many there are.
    pub blocks: u64,
    /// How many are free.
    pub free: u64,
    /// The free blocks that the person may use.
    pub available: u64,
    /// How many files it may hold.
    pub files: u64,
    /// How many more it takes.
    pub files_free: u64,
    /// The longest name.
    pub name_max: u32,
}

/// The files of one place: a share, a computer's folder, a phone.
///
/// Every call is made on the place's own thread, one after the other, and
/// may wait for the other side, but not without end: one that has no answer
/// within [`ANSWER_MAX`] gives up with an error of [`is_lost`], and the
/// calls that waited behind it fail with it.
///
/// Its nodes are numbered from [`ROOT`]. A number that [`Files::look_up`],
/// [`Files::make`], [`Files::link`] or [`Files::create`] gives is held
/// until [`Files::forget`] let go of it as many times.
pub trait Files: Send {
    /// How long the kernel may keep what it is told of a file.
    fn keeps(&self) -> Duration {
        KEEPS
    }

    /// Whether more than was asked for is read of a file that is read from
    /// front to back, and kept for a moment. Only the way to another
    /// computer or a phone is worth that.
    fn reads_ahead(&self) -> bool {
        true
    }

    /// What `name` in `folder` is.
    fn look_up(&mut self, who: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno>;

    /// The kernel lets go of node `node`, which it was given `count` times.
    fn forget(&mut self, node: u64, count: u64);

    /// What the file or folder `node` is.
    fn attributes(&mut self, who: Who, node: u64) -> Result<FileAttr, Errno>;

    /// What `node` is, through `handle`, by which it is open. Until
    /// something was read or written through it, that may be what was said
    /// when it was opened. After that the other side is asked: a program that
    /// copies a file, or removes it for good, looks so whether somebody else
    /// changed it meanwhile.
    fn look_through(&mut self, who: Who, node: u64, _handle: u64) -> Result<FileAttr, Errno> {
        self.attributes(who, node)
    }

    /// Makes `changes`, at least one, and says what the file is after them.
    fn set(&mut self, who: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno>;

    /// Where a symbolic link leads. A place without links has none.
    fn read_link(&mut self, _who: Who, _node: u64) -> Result<Vec<u8>, Errno> {
        Err(libc::EINVAL)
    }

    /// Makes `made` as `name` in `folder`, with the permission bits `mode`,
    /// from which the umask is taken off already.
    fn make(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        made: Made<'_>,
        mode: u32,
    ) -> Result<FileAttr, Errno>;

    /// Removes a file, or an empty folder if `is_folder`.
    fn remove(&mut self, who: Who, folder: u64, name: &OsStr, is_folder: bool)
    -> Result<(), Errno>;

    /// Renames `from` to `to`, each a folder and a name in it. What is at
    /// `to` is replaced if `replace`, and otherwise stays, with `EEXIST`:
    /// the other side looks and renames in one step, if it has such a step.
    fn rename(
        &mut self,
        who: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno>;

    /// Gives the file `node` another `name`, in `folder`. Most places cannot.
    fn link(
        &mut self,
        _who: Who,
        _node: u64,
        _folder: u64,
        _name: &OsStr,
    ) -> Result<FileAttr, Errno> {
        Err(libc::EPERM)
    }

    /// Opens a file as open(2)'s `flags` ask, and gives its handle. The other
    /// side says anew what the file is.
    fn open(&mut self, who: Who, node: u64, flags: i32) -> Result<u64, Errno>;

    /// Makes a file with the permission bits `mode`, opens it as open(2)'s
    /// `flags` ask, and gives its handle. One that is there is opened, unless
    /// `flags` have `O_EXCL`.
    fn create(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        mode: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), Errno>;

    /// Reads up to `size` bytes; fewer only at the end of the file.
    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno>;

    /// Writes `data`, and says how much of it was written. That much is
    /// with the other side from here on, though it may last there only once
    /// it is saved by [`Files::sync`]: the kernel tells a program nothing of
    /// what goes wrong when it closes the file.
    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno>;

    /// What was written lasts on the other side from here on.
    fn sync(&mut self, handle: u64) -> Result<(), Errno>;

    /// The open file is closed. Only the log hears of an error
    /// ([`Tree::reports`]). This and
    /// [`Files::forget`] never try to reach a computer that is lost.
    fn close(&mut self, handle: u64) -> Result<(), Errno>;

    /// What is in a folder, without `.` and `..`.
    fn list(&mut self, who: Who, node: u64) -> Result<Vec<Listed>, Errno>;

    /// How much room there is where `node` is.
    fn space(&mut self, who: Who, node: u64) -> Result<Space, Errno>;

    /// Nobody asks any more: closes what is open and leaves.
    fn end(&mut self);
}

/// The longest that a call of [`Files`] waits for the other side.
pub const ANSWER_MAX: Duration = Duration::from_secs(20);

/// The longest name of a file, as the kernel takes one of a listing.
const NAME_MAX: usize = 1024;

/// Whether `name`, which another computer or a phone gave, can be the name
/// of a file. The kernel refuses the whole listing for one that cannot.
#[must_use]
pub fn is_name(name: &OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    !matches!(bytes, b"" | b"." | b"..")
        && bytes.len() <= NAME_MAX
        && !bytes.iter().any(|byte| matches!(byte, b'/' | 0))
}

/// Whether `error` says that the other side is not to be reached, so that
/// whoever waits behind the call need not try it too.
#[must_use]
pub fn is_lost(error: Errno) -> bool {
    matches!(
        error,
        libc::ETIMEDOUT
            | libc::ENOTCONN
            | libc::ECONNREFUSED
            | libc::ECONNRESET
            | libc::ECONNABORTED
            | libc::EHOSTUNREACH
            | libc::ENETUNREACH
            | libc::ENODEV
    )
}

/// The attributes of a folder of `owner`'s with `mode` that has nothing of
/// its own to say, as the folders above the places.
#[must_use]
pub fn folder(owner: Who, mode: u16) -> FileAttr {
    FileAttr {
        ino: ROOT,
        size: 0,
        blocks: 0,
        atime: UNIX_EPOCH,
        mtime: UNIX_EPOCH,
        ctime: UNIX_EPOCH,
        crtime: UNIX_EPOCH,
        kind: FileType::Directory,
        perm: mode,
        nlink: 2,
        uid: owner.uid,
        gid: owner.gid,
        rdev: 0,
        blksize: 4096,
        flags: 0,
    }
}

/// `attributes` with every time set to `at`.
#[must_use]
pub fn dated(attributes: FileAttr, at: SystemTime) -> FileAttr {
    FileAttr { atime: at, mtime: at, ctime: at, crtime: at, ..attributes }
}

#[cfg(test)]
mod tests;
