// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods of directories and files (radix-directory(2),
//! radix-file(2)), and the ring's read, write and sync operations.
//!
//! A directory capability names a place in the tree (`fs::FileObject`);
//! every path a method takes is copied in from the caller, checked, and
//! resolved beneath that place (`radix_vfs::mount::Vfs`), so a program
//! reaches only what its directory capabilities lead to. Data moves
//! between the caller's memory and the page cache's pages, a piece at a
//! time, without a buffer of its own in between. The capability `open`
//! makes has the rights the caller asked for and its directory has, never
//! more, and the object it names is charged to the caller's process.
//!
//! Since Phase 8 a file object is an open file description: reads and
//! writes at CURRENT use its offset, and those of a pipe's end, a
//! socket or a terminal's side go to the pipe, the socket or the terminal
//! (`fs::pipe`, `fs::socket`, `fs::tty`), which may wait. Opening a
//! terminal makes it the controlling terminal of a session leader that
//! has none, unless asked not to. Since Phase 9 directories name sockets
//! and connect them, and sockets listen, accept, and send files. Since
//! Phase 12 network sockets (`fs::inet`) are bound and connected through
//! network capabilities, whose rights and ports allow it (ADR 0183).

use alloc::sync::Arc;
use core::mem::size_of;
use core::ops::Range;
use core::sync::atomic::Ordering;

use radix_abi::capability::SlotFlags;
use radix_abi::directory::{
    self, AttachOverFlags, AttributeFlags, FileKind, FilesystemKind, LinkFlags, MakeViewFlags,
    MountFlags, OpenFlags, PathFlags,
};
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::file::{DescriptionFlags, LineageEntry, LockKind, LockOwner, SocketFlags, Whence};
use radix_abi::process::{LimitKind, MAX_SLOTS, UNLIMITED};
use radix_abi::signal::SIGXFSZ;
use radix_abi::startup::{SLOT_FD_BASE, SLOT_ROOT};
use radix_abi::{UserBuffer, file, terminal};
use radix_cap::{CapError, Capability, ObjectKind, Rights, SlotRef, SpaceId};
use radix_hal::UserMode;
use radix_klog::info;
use radix_linux::notify::{IN_ACCESS, IN_ATTRIB, IN_MODIFY};
use radix_mm::{Flags, HEAP};
use radix_net::ports::Ranges;
use radix_net::subnet::RESOLVER_PORT;
use radix_vfs::attributes;
use radix_vfs::mount::{Location, Mount, OpenFlags as VfsOpen};
use radix_vfs::view::AttachFlags;
use radix_vfs::writes::Writer;
use radix_vfs::{
    Access, AccessChange, FsKind, In, Kind, NodeRef, Out, PATH_MAX, Setting, Slice, SliceMut, Who,
    want,
};

use super::account::Account;
use super::memory::cap_rights;
use super::methods::{Answer, answer};
use super::names::Identity;
use super::notices;
use super::objects::{self, Found, Object};
use super::users::{Caller, UserMapRef};
use super::{Result, UserRef, UserThread, cap_error, error};
use crate::fs::{self, Description, FileObject, FileRef, inet, locks, notify, pipe, socket, tty};
use crate::net::firewall::Owner;
use crate::net::space::{Routed, SpaceRef};
use crate::net::{self, Reach};
use crate::{Arch, caps};

/// The most bytes one read or write moves, as on Linux.
pub const IO_MAX: u64 = 0x7fff_f000;

/// A path copied in from a program: on the stack when it is short, on the
/// heap when it is long. A method copies it into a place of its own
/// ([`Path::Empty`], then [`Path::copy`]), where it stays: returning a
/// short one would move its 136 bytes twice, each a string move.
enum Path {
    /// No path yet, for [`Path::copy`] to fill: making one stores its tag
    /// alone.
    Empty,
    Short([u8; 128], usize),
    Long(alloc::vec::Vec<u8, radix_mm::Kmalloc>),
}

impl Path {
    /// Copies the path in `buffer` from the caller into this one, and
    /// gives it back.
    #[inline(always)]
    fn copy(&mut self, buffer: UserBuffer) -> Result<&Path> {
        if buffer.len > PATH_MAX as u64 {
            return Err(fs::status(radix_vfs::Error::NameTooLong));
        }
        if !radix_ipc::range::user_bytes(buffer.address, buffer.len) {
            return Err(error(Kernel::BadAddress));
        }
        let len = buffer.len as usize;
        if len > 128 {
            let mut bytes = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            bytes.try_reserve_exact(len).map_err(|_| error(Kernel::NoMemory))?;
            while bytes.len() < len {
                // Room was reserved above.
                let _ = bytes.push_within_capacity(0);
            }
            *self = Path::Long(bytes);
        } else {
            *self = Path::Short([0; 128], len);
        }
        let bytes = match self {
            Path::Empty => &mut [],
            Path::Short(bytes, len) => &mut bytes[..*len],
            Path::Long(bytes) => &mut bytes[..],
        };
        if !Arch::copy_from_user(bytes, buffer.address) {
            return Err(error(Kernel::BadAddress));
        }
        Ok(self)
    }

    /// [`Path::copy`], from where `paths` says: for the Linux table's
    /// calls, the path at the index `buffer`'s address gives.
    #[inline(always)]
    fn take(&mut self, buffer: UserBuffer, paths: Paths<'_>) -> Result<&Path> {
        match paths {
            Paths::Caller => self.copy(buffer),
            Paths::Given(given) => self.given(buffer.address, given),
        }
    }

    /// Copies the path at `index` in `given`, in the kernel's memory, into
    /// this one, and gives it back. Out of line, unlike [`Path::copy`]:
    /// inlined into each method that takes a path, it would add its own
    /// short path to the frame of `directory_call` for each of them.
    #[inline(never)]
    fn given(&mut self, index: u64, given: &[&[u8]]) -> Result<&Path> {
        let bytes = usize::try_from(index)
            .ok()
            .and_then(|index| given.get(index))
            .ok_or(Kernel::InvalidArgument.status(0))?;
        if bytes.len() > PATH_MAX {
            return Err(fs::status(radix_vfs::Error::NameTooLong));
        }
        if bytes.len() > 128 {
            let mut copy = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            radix_mm::bytes::extend(&mut copy, bytes).map_err(|_| error(Kernel::NoMemory))?;
            *self = Path::Long(copy);
        } else {
            *self = Path::Short([0; 128], bytes.len());
            if let Path::Short(short, _) = self {
                short[..bytes.len()].copy_from_slice(bytes);
            }
        }
        Ok(self)
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Path::Empty => &[],
            Path::Short(bytes, len) => &bytes[..*len],
            Path::Long(bytes) => &bytes[..],
        }
    }

    /// The path, checked (radix_vfs::path::parse).
    fn as_str(&self) -> Result<&str> {
        radix_vfs::path::parse(self.bytes()).map_err(fs::status)
    }

    /// The bytes as a mount's source, which names it in the mounts list:
    /// text, as `//server/share` or a device's name is, without NULs.
    fn as_source(&self) -> Result<&str> {
        match core::str::from_utf8(self.bytes()) {
            Ok(text) if !text.contains('\0') => Ok(text),
            _ => Err(fs::status(radix_vfs::Error::BadName)),
        }
    }

    /// The bytes as a symbolic link's target: UTF-8, which may start with
    /// `/` (the VFS checks the rest).
    fn as_target(&self) -> Result<&str> {
        core::str::from_utf8(self.bytes()).map_err(|_| fs::status(radix_vfs::Error::BadName))
    }
}

/// Where the paths a directory method's arguments name are.
#[derive(Clone, Copy)]
pub enum Paths<'a> {
    /// In the caller's memory, where the arguments say: a program's own
    /// calls.
    Caller,
    /// In the kernel's: the Linux table's calls (ADR 0611), which join a
    /// relative path to the working directory first. A path argument's
    /// address is the index of its path here.
    Given(&'a [&'a [u8]]),
}

/// The methods the Linux table calls with [`Paths::Given`]: those whose
/// paths [`Path::take`] reads.
const GIVEN_PATHS: [u32; 18] = [
    directory::OPEN,
    directory::MAKE_DIRECTORY,
    directory::REMOVE,
    directory::RENAME,
    directory::RENAME_NEW,
    directory::STAT,
    directory::SET_TIMES,
    directory::SET_ACCESS,
    directory::MAKE_LINK,
    directory::LINK,
    directory::MAKE_NODE,
    directory::READ_LINK,
    directory::REAL_PATH,
    directory::BIND_SOCKET,
    directory::CONNECT_SOCKET,
    directory::SEND_DATAGRAM,
    directory::CHECK_ACCESS,
    directory::SET_SIZE,
];

/// A caller's buffer to read into, checked to be in user memory.
struct UserOut {
    address: u64,
    len: usize,
}

impl Out for UserOut {
    fn len(&self) -> usize {
        self.len
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> radix_vfs::Result<()> {
        if at.checked_add(bytes.len()).is_none_or(|end| end > self.len)
            || !Arch::copy_to_user(self.address + at as u64, bytes)
        {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }

    fn put_now(&mut self, at: usize, bytes: &[u8]) -> radix_vfs::Result<bool> {
        if at.checked_add(bytes.len()).is_none_or(|end| end > self.len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(super::copy_to_user_now(self.address + at as u64, bytes))
    }

    fn fault_in(&mut self, at: usize, len: usize) -> radix_vfs::Result<()> {
        if at.checked_add(len).is_none_or(|end| end > self.len)
            || !super::fault_in(self.address + at as u64, len, true)
        {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }

    fn put_frames(&mut self, at: usize, phys: u64, len: usize) -> Option<radix_vfs::Result<()>> {
        if at.checked_add(len).is_none_or(|end| end > self.len)
            || !Arch::copy_frames_to_user(self.address + at as u64, phys, len)
        {
            return Some(Err(radix_vfs::Error::BadAddress));
        }
        Some(Ok(()))
    }

    fn put_frames_now(
        &mut self,
        at: usize,
        phys: u64,
        len: usize,
    ) -> Option<radix_vfs::Result<bool>> {
        if at.checked_add(len).is_none_or(|end| end > self.len) {
            return Some(Err(radix_vfs::Error::BadAddress));
        }
        let address = self.address + at as u64;
        Some(Ok(super::copy_now(|| Arch::copy_frames_to_user(address, phys, len))))
    }

    fn lend(
        &mut self,
        at: usize,
        len: usize,
        align: usize,
        with: radix_vfs::Borrower<'_>,
    ) -> Option<radix_vfs::Result<usize>> {
        lend(self.address, self.len, (at, len, align), true, with)
    }
}

/// A caller's buffer to write from.
struct UserIn {
    address: u64,
    len: usize,
}

impl In for UserIn {
    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<()> {
        if at.checked_add(out.len()).is_none_or(|end| end > self.len)
            || !Arch::copy_from_user(out, self.address + at as u64)
        {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }

    fn get_now(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<bool> {
        if at.checked_add(out.len()).is_none_or(|end| end > self.len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(super::copy_from_user_now(out, self.address + at as u64))
    }

    fn fault_in(&self, at: usize, len: usize) -> radix_vfs::Result<()> {
        if at.checked_add(len).is_none_or(|end| end > self.len)
            || !super::fault_in(self.address + at as u64, len, false)
        {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }

    fn get_frames(&self, at: usize, phys: u64, len: usize) -> Option<radix_vfs::Result<()>> {
        if at.checked_add(len).is_none_or(|end| end > self.len)
            || !Arch::copy_user_to_frames(phys, self.address + at as u64, len)
        {
            return Some(Err(radix_vfs::Error::BadAddress));
        }
        Some(Ok(()))
    }

    fn get_frames_now(&self, at: usize, phys: u64, len: usize) -> Option<radix_vfs::Result<bool>> {
        if at.checked_add(len).is_none_or(|end| end > self.len) {
            return Some(Err(radix_vfs::Error::BadAddress));
        }
        let address = self.address + at as u64;
        Some(Ok(super::copy_now(|| Arch::copy_user_to_frames(phys, address, len))))
    }

    fn lend(
        &self,
        at: usize,
        len: usize,
        align: usize,
        with: radix_vfs::Borrower<'_>,
    ) -> Option<radix_vfs::Result<usize>> {
        lend(self.address, self.len, (at, len, align), false, with)
    }
}

/// A caller's buffers taken as one, in order: the parts of a Linux
/// program's `iovec` array (ADR 0610), each checked to be in user memory,
/// the whole cut at [`IO_MAX`]. Its bytes are copied to and from the
/// parts, never lent.
pub(super) struct Buffers<'a> {
    parts: &'a [UserBuffer],
    /// The bytes of the parts passed over, which are no longer in it.
    skipped: usize,
    len: usize,
}

impl<'a> Buffers<'a> {
    /// `parts` as one buffer; bad_address if one of them is not in user
    /// memory.
    pub(super) fn new(parts: &'a [UserBuffer]) -> Result<Buffers<'a>> {
        let mut len = 0u64;
        for part in parts {
            if !radix_ipc::range::user_bytes(part.address, part.len) {
                return Err(error(Kernel::BadAddress));
            }
            len = len.saturating_add(part.len);
        }
        Ok(Buffers { parts, skipped: 0, len: len.min(IO_MAX) as usize })
    }

    /// Passes over its first `n` bytes, which it then no longer holds.
    pub(super) fn skip(&mut self, n: usize) {
        let n = n.min(self.len);
        self.skipped += n;
        self.len -= n;
    }

    /// Whether `len` bytes from `at` are all in it.
    fn holds(&self, at: usize, len: usize) -> bool {
        at.checked_add(len).is_some_and(|end| end <= self.len)
    }

    /// Calls `each` with the address in its part of each piece of the
    /// `len` bytes from `at`, which [`Buffers::holds`], and the range of
    /// those bytes the piece is, until `each` says false: whether it never
    /// did.
    fn pieces(
        &self,
        at: usize,
        len: usize,
        mut each: impl FnMut(u64, Range<usize>) -> bool,
    ) -> bool {
        let (mut from, end) = (self.skipped + at, self.skipped + at + len);
        let mut start = 0;
        for part in self.parts {
            if from >= end {
                break;
            }
            let part_end = start + part.len as usize;
            if from < part_end {
                let n = part_end.min(end) - from;
                let done = from - self.skipped - at;
                if !each(part.address + (from - start) as u64, done..done + n) {
                    return false;
                }
                from += n;
            }
            start = part_end;
        }
        true
    }
}

impl Out for Buffers<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> radix_vfs::Result<()> {
        let copied = |address, range: Range<usize>| Arch::copy_to_user(address, &bytes[range]);
        if !self.holds(at, bytes.len()) || !self.pieces(at, bytes.len(), copied) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }

    fn put_now(&mut self, at: usize, bytes: &[u8]) -> radix_vfs::Result<bool> {
        if !self.holds(at, bytes.len()) {
            return Err(radix_vfs::Error::BadAddress);
        }
        let copy = |address, range: Range<usize>| super::copy_to_user_now(address, &bytes[range]);
        Ok(self.pieces(at, bytes.len(), copy))
    }

    fn fault_in(&mut self, at: usize, len: usize) -> radix_vfs::Result<()> {
        let made = |address, range: Range<usize>| super::fault_in(address, range.len(), true);
        if !self.holds(at, len) || !self.pieces(at, len, made) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }
}

impl In for Buffers<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<()> {
        let len = out.len();
        let copied = |address, range: Range<usize>| Arch::copy_from_user(&mut out[range], address);
        if !self.holds(at, len) || !self.pieces(at, len, copied) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }

    fn get_now(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<bool> {
        let len = out.len();
        if !self.holds(at, len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        let copy =
            |address, range: Range<usize>| super::copy_from_user_now(&mut out[range], address);
        Ok(self.pieces(at, len, copy))
    }

    fn fault_in(&self, at: usize, len: usize) -> radix_vfs::Result<()> {
        let made = |address, range: Range<usize>| super::fault_in(address, range.len(), false);
        if !self.holds(at, len) || !self.pieces(at, len, made) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Ok(())
    }
}

/// The first `len` bytes of `data`, which RLIMIT_FSIZE lets a write
/// take. Its bytes are copied, never lent.
struct Cut<'a> {
    data: &'a dyn In,
    len: usize,
}

impl In for Cut<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<()> {
        if at.checked_add(out.len()).is_none_or(|end| end > self.len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        self.data.get(at, out)
    }

    fn get_now(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<bool> {
        if at.checked_add(out.len()).is_none_or(|end| end > self.len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        self.data.get_now(at, out)
    }

    fn get_frames_now(&self, at: usize, phys: u64, len: usize) -> Option<radix_vfs::Result<bool>> {
        if at.checked_add(len).is_none_or(|end| end > self.len) {
            return Some(Err(radix_vfs::Error::BadAddress));
        }
        self.data.get_frames_now(at, phys, len)
    }

    fn fault_in(&self, at: usize, len: usize) -> radix_vfs::Result<()> {
        if at.checked_add(len).is_none_or(|end| end > self.len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        self.data.fault_in(at, len)
    }
}

/// [`Out::lend`] and [`In::lend`] for a caller's buffer of `size` bytes
/// at `address`: `len` bytes from `at`, as far as
/// [`radix_block::MAX_FRAMES`] parts of pages reach, if their address is
/// a multiple of `align`, to a device that writes them if `write`. A
/// range outside the buffer, or memory that cannot be lent, is copied
/// instead, which reports the bad address if there is one.
fn lend(
    address: u64,
    size: usize,
    (at, len, align): (usize, usize, usize),
    write: bool,
    with: radix_vfs::Borrower<'_>,
) -> Option<radix_vfs::Result<usize>> {
    let start = address + at as u64;
    if len == 0
        || at.checked_add(len).is_none_or(|end| end > size)
        || align == 0
        || !start.is_multiple_of(align as u64)
    {
        return None;
    }
    let page = radix_abi::address_space::PAGE_SIZE;
    let head = (page - start % page) as usize;
    let n = len.min(head + (radix_block::MAX_FRAMES - 1) * page as usize);
    super::lend(start, n, write, |frames| with(frames).map(|()| n))
}

/// Checks a caller's buffer and caps it at [`IO_MAX`].
fn user_range(buffer: UserBuffer) -> Result<(u64, usize)> {
    let len = buffer.len.min(IO_MAX);
    if !radix_ipc::range::user_bytes(buffer.address, len) {
        return Err(error(Kernel::BadAddress));
    }
    Ok((buffer.address, len as usize))
}

pub(super) fn vfs() -> Result<&'static radix_vfs::mount::Vfs> {
    fs::vfs().ok_or(error(Kernel::Gone))
}

pub(super) fn file_kind(kind: Kind) -> FileKind {
    match kind {
        Kind::File => FileKind::File,
        Kind::Directory => FileKind::Directory,
        Kind::BlockDevice => FileKind::BlockDevice,
        Kind::CharDevice => FileKind::CharDevice,
        Kind::Pipe => FileKind::Pipe,
        Kind::Symlink => FileKind::Symlink,
        Kind::Socket => FileKind::Socket,
    }
}

fn filesystem_kind(kind: FsKind) -> FilesystemKind {
    match kind {
        FsKind::Tmpfs => FilesystemKind::Tmpfs,
        FsKind::Fat => FilesystemKind::Fat,
        FsKind::Btrfs => FilesystemKind::Btrfs,
        FsKind::Exfat => FilesystemKind::Exfat,
        FsKind::Ext4 => FilesystemKind::Ext4,
        FsKind::Ntfs => FilesystemKind::Ntfs,
        FsKind::Iso9660 => FilesystemKind::Iso9660,
        FsKind::Udf => FilesystemKind::Udf,
        FsKind::Proc => FilesystemKind::Proc,
        FsKind::Sys => FilesystemKind::Sys,
        FsKind::Dev => FilesystemKind::Dev,
        FsKind::Boot => FilesystemKind::Bootfs,
        FsKind::Pipe => FilesystemKind::Pipe,
        FsKind::Fuse => FilesystemKind::Fuse,
        FsKind::Shm => FilesystemKind::Shm,
    }
}

/// What `at`'s filesystem says of itself, as `directory::INFO` and
/// `file::FILESYSTEM_INFO` give it.
fn filesystem_info(at: &Location) -> directory::InfoResults {
    let info = at.mount.fs.info_at(&*at.node);
    directory::InfoResults {
        filesystem: filesystem_kind(at.mount.fs.kind()),
        // Read-only too beneath a view's read-only entry.
        flags: if at.read_only() { MountFlags::READ_ONLY } else { MountFlags::NONE },
        block_size: info.block_size,
        blocks: info.blocks,
        free: info.free,
        files: info.files,
        free_files: info.free_files,
    }
}

/// What the filesystem of what `found` designates says of itself, or, with
/// `path`, that of what the path leads to beneath it, a directory. The
/// path is only looked up, which needs no more than searching the
/// directories on the way: nothing is opened.
pub(super) fn filesystem_of(found: &Found, path: Option<&[u8]>) -> Result<directory::InfoResults> {
    let Some(path) = path else {
        return Ok(filesystem_info(&itself(found, Rights::NONE)?.at));
    };
    let me = Caller::new();
    let dir = directory_of(found, Rights::READ)?;
    let path = radix_vfs::path::parse(path).map_err(fs::status)?;
    let who = who(&me, found.cap.rights(), dir)?;
    Ok(filesystem_info(&resolve(&who, &dir.at, path, PathFlags::NONE)?))
}

/// The rights a directory capability's `open` hands on, besides copy and
/// transfer.
const OPEN_RIGHTS: Rights = Rights::READ.union(Rights::WRITE).union(Rights::CONTROL);

/// The most rights `make_view` gives the view's root, besides the bypass
/// right (ADR 0215): [`view_rights`] says which it gives.
const VIEW_RIGHTS: Rights = Rights::READ
    .union(Rights::WRITE)
    .union(Rights::CONTROL)
    .union(Rights::COPY)
    .union(Rights::TRANSFER);

/// The rights of a directory's capability that change what is beneath it,
/// or what is mounted or attached there.
const CHANGING: Rights = Rights::WRITE.union(Rights::CONTROL);

/// The rights of `cap`, a capability to the directory `dir`, that the
/// calling process may use: all of them, or none that changes anything if
/// `dir` was opened to be written through for one user alone and the
/// process acts for another. What a call hands on of a directory's rights,
/// or makes in its name, it takes from here, never from `cap`, or whoever
/// was sent the directory would write in its sender's name through what
/// the call made.
pub(super) fn usable_rights(cap: &Capability, dir: &FileObject) -> Rights {
    if dir.may_write_through() { cap.rights() } else { cap.rights().difference(CHANGING) }
}

/// The rights of a view's root made in the name of `dir`, from its
/// capability `cap`: all of a view's, with the bypass right if `cap` has
/// it, but the write right only if the caller may write through `cap`. A
/// place that is attached to be read only stops no write to a device, a
/// pipe or a System V object there, so the root's own right has to.
fn view_rights(cap: &Capability, dir: &FileObject) -> Rights {
    let handed = Rights::WRITE.union(Rights::BYPASS);
    VIEW_RIGHTS.difference(handed).union(usable_rights(cap, dir).intersection(handed))
}

/// The status a view's error becomes: as a file's, but what cannot be
/// attached, or is no view, is not_supported rather than an argument the
/// call does not take.
fn view_status(err: radix_vfs::Error) -> radix_abi::Status {
    match err {
        radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
        err => fs::status(err),
    }
}

/// Checks that the caller may use the rights `needs`, which `cap` has, on
/// its directory `dir`. Only a call that changes something looks at `dir`.
fn usable(cap: &Capability, dir: &FileObject, needs: Rights) -> Result<()> {
    if !needs.intersection(CHANGING).is_empty() && !usable_rights(cap, dir).contains(needs) {
        return Err(fs::status(radix_vfs::Error::Denied));
    }
    Ok(())
}

/// The directory `found` designates, if its capability has the rights
/// `needs` and the caller may use them ([`usable_rights`]): `found` is what
/// the system call found in the slot the caller named, so the slot is not
/// looked at again.
fn directory_of(found: &Found, needs: Rights) -> Result<&FileRef> {
    found.cap.check(ObjectKind::Directory, needs).map_err(cap_error)?;
    match &found.object {
        Some(Object::Directory(dir)) => {
            usable(&found.cap, dir, needs)?;
            Ok(dir)
        }
        _ => Err(error(Kernel::Gone)),
    }
}

/// The directory in the caller's slot `slot`, as [`directory_of`] has it,
/// for a call that takes another beside its own, and the rights of its
/// capability that the caller may use.
fn other_directory(cspace: SpaceId, slot: u32, needs: Rights) -> Result<(Rights, FileRef)> {
    let (cap, dir) = objects::directory(cspace, slot, needs)?;
    usable(&cap, &dir, needs)?;
    Ok((usable_rights(&cap, &dir), dir))
}

/// What a view's `attach` or `attach_over` is given in the caller's slot
/// `slot`, a directory or a file, as [`other_directory`] has it.
fn attached(cspace: SpaceId, slot: u32) -> Result<(Rights, FileRef)> {
    match objects::find_object(cspace, slot) {
        Some(Object::File(_)) => {
            let (cap, file) = objects::file(cspace, slot, Rights::READ)?;
            Ok((cap.rights(), file))
        }
        _ => other_directory(cspace, slot, Rights::READ),
    }
}

/// Who a call `me` makes through a capability with `rights` to `object`
/// acts for: the object's name, which passes the second gate with the
/// bypass right (ADR 0214). A name whose user was ended since is denied
/// (ADR 0220). A directory opened with `absolute_links_leave` has its
/// walks leave by a symbolic link with an absolute target (ADR 0498).
/// Through a capability with a user map, also who `me` is inside the
/// map, which the mapped gate checks (ADR 0632).
pub(super) fn who<'a>(me: &'a Caller, rights: Rights, object: &'a FileObject) -> Result<Who<'a>> {
    acting(me, rights.contains(Rights::BYPASS), object)
}

/// [`who`], for a capability that has the bypass right if `bypass`. A
/// mapped capability never passes the gate: what its holder reaches is
/// the person's, and what it shows is checked again.
pub(super) fn acting<'a>(me: &'a Caller, bypass: bool, object: &'a FileObject) -> Result<Who<'a>> {
    let map = object.name.map.as_ref();
    let who = object
        .name
        .who(bypass && map.is_none())
        .ok_or_else(|| fs::status(radix_vfs::Error::Denied))?;
    Ok(Who {
        absolute_links_leave: object.description().absolute_links_leave,
        inside: map.map(|map| me.inside(map)),
        ..who
    })
}

/// Checks that the caller, holding `file`, an end of a named pipe, with
/// `rights`, may open the pipe's `node` to write, as `open` checks: a
/// restore that puts bytes in the pipe writes them in its place.
///
/// # Errors
///
/// denied, as `open` fails.
pub(crate) fn may_write_named(rights: Rights, file: &FileObject, node: &NodeRef) -> Result<()> {
    let me = Caller::new();
    let mut at = file.at.clone();
    at.node = node.clone();
    check_access(&who(&me, rights, file)?, &at, want::WRITE)
}

/// The file `found` designates, if its capability has the rights `needs`,
/// as [`directory_of`].
fn file_of(found: &Found, needs: Rights) -> Result<&FileRef> {
    found.cap.check(ObjectKind::File, needs).map_err(cap_error)?;
    match &found.object {
        Some(Object::File(file)) => Ok(file),
        _ => Err(error(Kernel::Gone)),
    }
}

/// The size of the file `found` designates, as `stat` has it.
pub(super) fn file_size(found: &Found) -> Result<u64> {
    Ok(file_of(found, Rights::NONE)?.at.node.stat().size)
}

/// Whether `terminal::READABLE` has an answer for `file`: any pipe or
/// socket does, and of the nodes of a filesystem a regular file.
fn has_unread_count(file: &FileObject) -> bool {
    !matches!(target(file), Target::Node) || file.at.node.stat().kind == radix_vfs::Kind::File
}

/// How many bytes of the regular file `file` are left to read from its
/// description's offset, as Linux's FIONREAD counts them: none at or
/// past its end. At most `i32::MAX`, which a 32-bit count holds.
fn unread_in_file(file: &FileObject) -> usize {
    let size = file.at.node.stat().size;
    let at = *file.offset.lock();
    usize::try_from(size.saturating_sub(at).min(i32::MAX as u64)).unwrap_or(0)
}

/// `control`'s CLONE and CLONE_RANGE (ADR 0139): the file `file`, which
/// `found` holds open for writing, takes the data of the one the request
/// names, open for reading, as Linux's FICLONE and FICLONERANGE.
fn clone_file(user: &UserRef, found: &Found, file: &FileRef, a: &file::ControlArgs) -> Result<()> {
    found.cap.check(ObjectKind::File, Rights::WRITE).map_err(cap_error)?;
    // Linux's struct file_clone_range: the source, its offset, the length
    // and the offset in the file.
    let mut range = [0u64; 4];
    if a.request == file::CLONE {
        range[0] = a.argument;
    } else {
        let mut bytes = [0u8; 32];
        if a.size < 32 || !Arch::copy_from_user(&mut bytes, a.buffer) {
            return Err(error(Kernel::BadAddress));
        }
        for (word, chunk) in range.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *word = u64::from_le_bytes(*chunk);
        }
    }
    clone_range(user, file, range)
}

/// [`clone_file`]'s work for the Linux table (ADR 0611), whose
/// `FICLONERANGE` record is in the kernel's memory with its source
/// descriptor turned into a slot: the file `found` designates, open for
/// writing, takes the data `range` names. A file that is not one of a
/// filesystem is not_terminal, as `control` answers.
pub(super) fn clone_range_of(user: &UserRef, found: &Found, range: [u64; 4]) -> Result<()> {
    let file = file_of(found, Rights::NONE)?;
    if !matches!(target(file), Target::Node) {
        return Err(error(Kernel::NotTerminal));
    }
    found.cap.check(ObjectKind::File, Rights::WRITE).map_err(cap_error)?;
    clone_range(user, file, range)
}

/// Makes `file` share the data `range` names: Linux's struct
/// file_clone_range as four words, the slot of the source first.
fn clone_range(user: &UserRef, file: &FileRef, range: [u64; 4]) -> Result<()> {
    let slot = u32::try_from(range[0]).map_err(|_| error(Kernel::NoSuchSlot))?;
    let (_, source) = objects::file(user.cspace, slot, Rights::READ)?;
    file.at.writable().map_err(fs::status)?;
    changes_contents(file)?;
    // A filesystem that cannot clone is EOPNOTSUPP, as on Linux.
    file.at.node.clone_range(&source.at.node, range[1], range[2], range[3]).map_err(
        |err| match err {
            radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
            err => fs::status(err),
        },
    )?;
    fs::writeback::throttle();
    Ok(())
}

/// A request of an input file (radix-input(2)): the hub's own, which
/// writes the caller's buffer and looks in its slots through these.
#[inline(never)]
fn input_control(
    user: &UserRef,
    found: &Found,
    file: &FileRef,
    a: &file::ControlArgs,
) -> Result<u64> {
    let copy_out = |bytes: &[u8]| {
        if a.size < bytes.len() as u64 || !Arch::copy_to_user(a.buffer, bytes) {
            return Err(error(Kernel::BadAddress));
        }
        Ok(())
    };
    // The file of a screen's holder names the holder, whatever its
    // rights: a copy with none is the proof inputd(8) is shown.
    let file_in = |slot: u32| objects::file(user.cspace, slot, Rights::NONE).map(|(_, file)| file);
    let call = crate::input::Call {
        request: a.request,
        argument: a.argument,
        size: a.size,
        may_write: found.cap.check(ObjectKind::File, Rights::WRITE).is_ok(),
        copy_out: &copy_out,
        file_in: &file_in,
    };
    crate::input::control(file, &call)
}

/// A request of a display holder's file (radix-display(2)): the layer's
/// own, which reads and writes the caller's buffer and looks in its
/// slots through these.
#[inline(never)]
fn display_control(
    user: &UserRef,
    found: &Found,
    file: &FileRef,
    a: &file::ControlArgs,
) -> Result<u64> {
    let within = |at: u64, len: usize| {
        let end = at.checked_add(len as u64).filter(|&end| end <= a.size)?;
        a.buffer.checked_add(end)?;
        Some(a.buffer + at)
    };
    let bad_address = || error(Kernel::BadAddress);
    let copy_in = |at: u64, bytes: &mut [u8]| {
        let from = within(at, bytes.len()).ok_or_else(bad_address)?;
        if Arch::copy_from_user(bytes, from) { Ok(()) } else { Err(bad_address()) }
    };
    let copy_out = |at: u64, bytes: &[u8]| {
        let to = within(at, bytes.len()).ok_or_else(bad_address)?;
        if Arch::copy_to_user(to, bytes) { Ok(()) } else { Err(bad_address()) }
    };
    let file_in = |slot: u32, write: bool| {
        let needs = if write { Rights::WRITE } else { Rights::READ };
        objects::file(user.cspace, slot, needs).map(|(_, file)| file)
    };
    let grow = |file: &FileRef, size: u64| {
        if file.at.node.stat().size >= size {
            return Ok(());
        }
        file.at.writable().map_err(fs::status)?;
        grows_within_file_size(user, &file.at.node, size)?;
        changes_contents(file)?;
        file.at.node.set_size(size).map_err(fs::status)
    };
    let call = crate::display::Call {
        request: a.request,
        argument: a.argument,
        size: a.size,
        who: user.process.number(),
        may_write: found.cap.check(ObjectKind::File, Rights::WRITE).is_ok(),
        copy_in: &copy_in,
        copy_out: &copy_out,
        file_in: &file_in,
        grow: &grow,
    };
    crate::display::control(file, &call)
}

/// The most [`send_file_of`] reads at once, into the kernel's memory.
const SEND_FILE_PIECE: usize = 64 * 1024;

/// Linux's `sendfile` (radix-linux(7)): up to `count` bytes of the file in
/// the caller's slot `from`, read at `offset`, or with CURRENT at its
/// description's offset, written to the file `found` designates as a
/// `write` would, a piece of at most [`SEND_FILE_PIECE`] bytes at a time
/// through the kernel's memory. It stops at the end of the file, at a
/// write that takes fewer bytes than it was given, or at an error, which
/// is the call's only if nothing was sent, as on Linux. A description read
/// at CURRENT moves past what was sent. Only a file's node is read, as
/// Linux reads only what it could map, and nothing is written to a
/// description that appends: invalid_argument. The count sent, and the
/// offset after it.
pub(super) fn send_file_of(
    user: &UserRef,
    found: &Found,
    from: u32,
    offset: u64,
    count: u64,
) -> Result<(u64, u64)> {
    let to = file_of(found, Rights::WRITE)?;
    let (_, source) = objects::file(user.cspace, from, Rights::READ)?;
    if source.is_special() || to.description().append {
        return Err(error(Kernel::InvalidArgument));
    }
    let piece = usize::try_from(count).unwrap_or(usize::MAX).min(SEND_FILE_PIECE);
    let mut buffer = radix_mm::bytes::zeroed(piece, HEAP.with(Flags::MAY_SLEEP))
        .map_err(|_| error(Kernel::NoMemory))?;
    let mut at = if offset == file::CURRENT { *source.offset.lock() } else { offset };
    let mut sent = 0u64;
    let stopped = loop {
        let want = usize::try_from(count - sent).unwrap_or(usize::MAX).min(piece);
        if want == 0 {
            break Ok(());
        }
        let read = match read_into(user, &source, at, &mut SliceMut(&mut buffer[..want]), false) {
            Ok(0) => break Ok(()),
            Ok(read) => read,
            Err(err) => break Err(err),
        };
        let data = &buffer[..usize::try_from(read).unwrap_or(want)];
        let written = match write_from(user, to, file::CURRENT, &Slice(data), false, false) {
            Ok(written) => written,
            Err(err) => break Err(err),
        };
        sent += written;
        at += written;
        if written < read {
            break Ok(());
        }
    };
    if offset == file::CURRENT {
        source.touch();
        *source.offset.lock() = at;
    }
    match stopped {
        Err(err) if sent == 0 => Err(err),
        _ => Ok((sent, at)),
    }
}

/// Linux's `fallocate` of mode 0 or FALLOC_FL_KEEP_SIZE (radix-linux(7)):
/// the file `found` designates, open for writing, becomes `end` bytes long
/// if it is shorter and `keep_size` is false, as `set_size` makes it,
/// under the caller's RLIMIT_FSIZE. No filesystem of Radix keeps room ahead
/// of writes, so that is all it does. As Linux's checks come: a pipe is
/// invalid_argument, anything else but a filesystem's regular file
/// not_supported, and an end past the largest offset too_big.
pub(super) fn allocate_of(user: &UserRef, found: &Found, end: u64, keep_size: bool) -> Result<()> {
    let file = file_of(found, Rights::WRITE)?;
    match target(file) {
        Target::Pipe(_) => return Err(error(Kernel::InvalidArgument)),
        Target::Node if file.at.node.stat().kind == radix_vfs::Kind::File => {}
        _ => return Err(error(Kernel::NotSupported)),
    }
    if end > i64::MAX as u64 {
        return Err(FileError::TooBig.status(0));
    }
    file.at.writable().map_err(fs::status)?;
    if keep_size || end <= file.at.node.stat().size {
        return changes_contents(file);
    }
    // Like the C library's posix_fallocate, it looks at the size and then
    // sets it: a write that makes the file longer in between is cut back
    // to `end` (docs/deferred.md).
    grows_within_file_size(user, &file.at.node, end)?;
    changes_contents(file)?;
    file.at.node.set_size(end).map_err(fs::status)?;
    if notify::watched() {
        notify::of_file(file, IN_MODIFY);
    }
    Ok(())
}

/// The socket's name that `path` beneath `dir` leads to, for `who` to connect
/// or send to, which needs write permission on it, as unix(7) has it. Fails
/// with denied where no socket is reached by its name (ADR 1482).
fn socket_at(who: &Who, dir: &FileObject, path: &Path) -> Result<NodeRef> {
    let named = vfs()?.resolve(who, &dir.at, path.as_str()?).map_err(fs::status)?;
    named.reaches_sockets().map_err(fs::status)?;
    who.check(&*named.node, want::WRITE).map_err(fs::status)?;
    Ok(named.node)
}

/// `send_datagram`: sends `data` as one datagram from the Unix socket in
/// the caller's slot `socket_slot` to the socket `path` names beneath the
/// directory `found` designates, with the files `files` gives. The bytes
/// it sent.
fn send_datagram_of(
    user: &UserRef,
    found: &Found,
    path: &Path,
    socket_slot: u32,
    data: &dyn radix_vfs::In,
    files: impl FnOnce() -> Result<Option<pipe::Files>>,
    flags: SocketFlags,
) -> Result<u64> {
    let me = Caller::new();
    let dir = directory_of(found, Rights::WRITE)?;
    let (_, file) = objects::file(user.cspace, socket_slot, Rights::WRITE)?;
    let socket = file.socket().ok_or(error(Kernel::NotSocket))?;
    let files = files()?;
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let who = who(&me, found.cap.rights(), dir)?;
    // Looked up once the datagram is known to be able to go, as on Linux.
    let mut find = || socket_at(&who, dir, path);
    let sender = socket::Peer::of(&user.process);
    let count = socket::send_datagram(socket, data, files, sender, non_blocking, &mut find)? as u64;
    user.process.note_written(count);
    Ok(count)
}

/// [`send_datagram_of`] for the Linux table (ADR 0610): the path and the
/// slots of the files in the kernel's memory.
pub(super) fn send_datagram_given(
    user: &UserRef,
    found: &Found,
    path: &[u8],
    socket_slot: u32,
    data: &dyn radix_vfs::In,
    slots: &[u32],
    flags: SocketFlags,
) -> Result<u64> {
    let mut taken = Path::Empty;
    let given = [path];
    let path = taken.take(UserBuffer { address: 0, len: 0 }, Paths::Given(&given))?;
    let files = || files_of_slots(user, slots);
    send_datagram_of(user, found, path, socket_slot, data, files, flags)
}

/// The directory interface, on the directory `found` in a slot.
pub fn directory_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    directory_call(user, found, label, args, Paths::Caller)
}

/// radix-directory(2)'s `rename`, and `rename_new` if not `replace`, whose
/// arguments are the same, for [`directory_call`]. Out of line: the two
/// names it acts for are not in that frame (ADR 0058).
#[inline(never)]
fn rename(
    me: &Caller,
    cspace: SpaceId,
    found: &Found,
    args: &[u64; 8],
    paths: Paths<'_>,
    replace: bool,
) -> Result<()> {
    let a = directory::RenameArgs::decode(args)?;
    let dir = directory_of(found, Rights::WRITE)?;
    let (to_rights, to_dir) = other_directory(cspace, a.to_dir, Rights::WRITE)?;
    let (mut from, mut to) = (Path::Empty, Path::Empty);
    let (from, to) = (from.take(a.from, paths)?, to.take(a.to, paths)?);
    let (who, to_who) = (who(me, found.cap.rights(), dir)?, who(me, to_rights, &to_dir)?);
    let (from, to) = (from.as_str()?, to.as_str()?);
    let moving = if notify::watched() {
        let sides = ((&who, &dir.at, from), (&to_who, &to_dir.at, to));
        notices::before_rename(vfs()?, sides.0, sides.1)
    } else {
        None
    };
    if replace {
        vfs()?.rename(&who, &dir.at, from, &to_who, &to_dir.at, to)
    } else {
        vfs()?.rename_new(&who, &dir.at, from, &to_who, &to_dir.at, to)
    }
    .map_err(fs::status)?;
    if let Some(moving) = moving {
        notices::renamed(moving);
    }
    Ok(())
}

/// Whether directory method `label` changes the names or nodes of a
/// filesystem each time it is done. An open does only when it makes or
/// cuts a file.
const fn changes_nodes(label: u32) -> bool {
    matches!(
        label,
        directory::MAKE_DIRECTORY
            | directory::REMOVE
            | directory::RENAME
            | directory::RENAME_NEW
            | directory::SET_TIMES
            | directory::SET_ACCESS
            | directory::SET_SIZE
            | directory::MAKE_LINK
            | directory::LINK
            | directory::MAKE_NODE
            | directory::BIND_SOCKET
            | directory::MAKE_SUBVOLUME
            | directory::SNAPSHOT
            | directory::REMOVE_SUBVOLUME
            | directory::SET_ATTRIBUTE
            | directory::REMOVE_ATTRIBUTE
    )
}

/// The directory interface, with the paths where `paths` says: the
/// caller's own, or the Linux table's (ADR 0611), for the methods in
/// [`GIVEN_PATHS`]. A method that changed something then waits with
/// writers for the disks, if too much waits for them (ADR 1261).
pub(super) fn directory_call(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
    paths: Paths<'_>,
) -> Result<Answer> {
    let answer = answer_directory(user, found, label, args, paths)?;
    if changes_nodes(label) {
        // With no lock held: the writeback thread may need the filesystem's.
        fs::writeback::throttle();
    }
    Ok(answer)
}

/// [`directory_call`]'s work. Out of line: the interface's one copy, for
/// both.
#[inline(never)]
fn answer_directory(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
    paths: Paths<'_>,
) -> Result<Answer> {
    let me = Caller::new();
    let cspace = user.cspace;
    if matches!(paths, Paths::Given(_)) && !GIVEN_PATHS.contains(&label) {
        return Err(error(Kernel::NoSuchMethod));
    }
    match label {
        directory::OPEN => {
            let a = directory::OpenArgs::decode(args)?;
            // Linux refuses to make a directory by open since 6.4.
            if a.flags.contains(OpenFlags::CREATE) && a.flags.contains(OpenFlags::DIRECTORY) {
                return Err(error(Kernel::InvalidArgument));
            }
            let mut asked = cap_rights(a.rights).intersection(OPEN_RIGHTS);
            let changes =
                a.flags.contains(OpenFlags::CREATE) || a.flags.contains(OpenFlags::TRUNCATE);
            let mut needs =
                Rights::READ.union(asked.intersection(Rights::READ.union(Rights::WRITE)));
            if changes {
                needs = needs.union(Rights::WRITE);
            }
            let dir = directory_of(found, needs)?;
            // Beneath a view, control would mount on, and attach in, the
            // places it attaches (ADR 0215).
            if dir.at.in_view() {
                asked = asked.difference(Rights::CONTROL);
            }
            let to = SlotRef::new(cspace, a.to);
            // The slot first when the open changes something, so that a
            // file is not made or cut for nothing; otherwise putting the
            // capability there finds out (`install`). One that may make a
            // file keeps the slot until it is filled (ADR 1456).
            let _made_for = if a.flags.contains(OpenFlags::CREATE) {
                set_aside(user, a.to, paths)?
            } else {
                if changes {
                    must_be_empty(to)?;
                }
                None
            };
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let create = if a.flags.contains(OpenFlags::CREATE) {
                Some(made_access(&dir.name, a.mode)?)
            } else {
                None
            };
            let flags = VfsOpen {
                create,
                exclusive: a.flags.contains(OpenFlags::EXCLUSIVE),
                truncate: a.flags.contains(OpenFlags::TRUNCATE),
                directory: a.flags.contains(OpenFlags::DIRECTORY),
                no_follow: a.flags.contains(OpenFlags::NO_FOLLOW),
                want: want_of(asked),
            };
            let mut who = who(&me, found.cap.rights(), dir)?;
            if flags.create.is_some() {
                who = making(user, who);
            }
            let opening = if notify::watched() {
                let creates = flags.create.is_some();
                notices::before_open(vfs()?, &who, &dir.at, path.as_str()?, creates)
            } else {
                None
            };
            let (mut at, kind, mut writer) =
                vfs()?.open_file(&who, &dir.at, path.as_str()?, flags).map_err(fs::status)?;
            let description = Description {
                append: a.flags.contains(OpenFlags::APPEND),
                non_blocking: a.flags.contains(OpenFlags::NON_BLOCKING),
                absolute_links_leave: kind == Kind::Directory
                    && a.flags.contains(OpenFlags::ABSOLUTE_LINKS_LEAVE),
                writes_by_user: kind == Kind::Directory
                    && a.flags.contains(OpenFlags::WRITES_BY_USER)
                    && user.process.user() == dir.name.user,
            };
            let close_on_exec = a.flags.contains(OpenFlags::CLOSE_ON_EXEC);
            let object_kind =
                if kind == Kind::Directory { ObjectKind::Directory } else { ObjectKind::File };
            let wanted = asked.intersection(object_kind.rights());
            let missing = wanted.difference(usable_rights(&found.cap, dir));
            if !missing.is_empty() {
                return Err(cap_error(CapError::MissingRights(missing)));
            }
            // The writer an open to cut took goes now, unless the handle
            // may write.
            if !wanted.contains(Rights::WRITE) {
                writer = None;
            }
            // The node's kind, unless it is replaced below.
            let mut known = Some(kind);
            // An end of a named pipe ends the wait of whoever opens the
            // other, and can't be taken back either (ADR 1456).
            let _opened_for = if kind == Kind::Pipe && flags.create.is_none() {
                set_aside(user, a.to, paths)?
            } else {
                None
            };
            // A filesystem's named pipe, device node or socket's name opens
            // what it stands for, on a read-only mount too (ADR 0135).
            if let Some(node) = stands_for(&at, kind, wanted, description.non_blocking)? {
                at.node = node;
                known = None;
            } else if object_kind == ObjectKind::File
                && wanted.contains(Rights::WRITE)
                && !writes_go_nowhere(&at)
            {
                at.writable().map_err(fs::status)?;
            }
            // The bypass right covers what is opened beneath.
            let bypass = found.cap.rights().intersection(Rights::BYPASS);
            let rights = wanted.union(Rights::COPY).union(Rights::TRANSFER).union(bypass);
            // The bytes the VFS took as a path above.
            let from = Some((&dir.opened, path.bytes()));
            let own = a.flags.contains(OpenFlags::CHANGES_BY_OWNER)
                && found.cap.rights().contains(Rights::WRITE);
            let opener = if own { user.process.number() } else { 0 };
            let name = dir.name.clone();
            let mut object =
                FileObject::opened_as(at, known, description, from, name, writer, opener)
                    .ok_or(error(Kernel::NoMemory))?;
            if let Some(opening) = opening {
                let cut = a.flags.contains(OpenFlags::TRUNCATE) && kind == Kind::File;
                // The right to write a directory is that to make names in it,
                // which each reader of one asks for too: a watch that heard
                // of a write as each closed it would wake a program that
                // looks at what it watches again and again.
                let writes = kind != Kind::Directory && wanted.contains(Rights::WRITE);
                notices::opened(&mut object, &opening, writes, cut);
            }
            let terminal = object.tty_handle().is_some().then(|| object.at.node.clone());
            install_file(user, to, object_kind, rights, object, close_on_exec)?;
            if let Some(node) = terminal
                && let Some(handle) = tty::handle_of(&node)
                && !handle.master
                && !a.flags.contains(OpenFlags::NO_TERMINAL)
            {
                tty::Tty::opened_by(handle.tty(), &user.process);
            }
            if changes {
                fs::writeback::throttle();
            }
            let results = directory::OpenResults { kind: file_kind(kind) };
            answer(label, directory::OpenResults::WORDS, results.encode())
        }
        directory::MAKE_DIRECTORY => {
            let a = directory::MakeDirectoryArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            // As Linux, mkdir takes no set-user-ID or set-group-ID bit
            // from its mode; the directory's own comes from its parent.
            let mut access = made_access(&dir.name, a.mode)?;
            access.mode &= !(radix_vfs::mode::SET_USER | radix_vfs::mode::SET_GROUP);
            let who = making(user, who(&me, found.cap.rights(), dir)?);
            vfs()?.make_directory(&who, &dir.at, path.as_str()?, access).map_err(fs::status)?;
            if notify::watched() {
                notices::made(vfs()?, &who, &dir.at, path.as_str()?, true);
            }
            answer(label, 0, [0; 8])
        }
        directory::REMOVE => {
            let a = directory::RemoveArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let who = who(&me, found.cap.rights(), dir)?;
            if notify::watched() {
                notices::remove(vfs()?, &who, &dir.at, path.as_str()?).map_err(fs::status)?;
            } else {
                vfs()?.remove(&who, &dir.at, path.as_str()?).map_err(fs::status)?;
            }
            answer(label, 0, [0; 8])
        }
        directory::RENAME | directory::RENAME_NEW => {
            rename(&me, cspace, found, args, paths, label == directory::RENAME)?;
            answer(label, 0, [0; 8])
        }
        directory::LIST => {
            let a = directory::ListArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let (address, len) = user_range(a.buffer)?;
            let results = list(&who(&me, found.cap.rights(), dir)?, dir, a.cursor, address, len)?;
            if notify::watched() {
                notify::of_file(dir, IN_ACCESS);
            }
            answer(label, directory::ListResults::WORDS, results.encode())
        }
        directory::STAT => {
            let a = directory::StatArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let who = who(&me, found.cap.rights(), dir)?;
            let follow = !a.flags.contains(PathFlags::NO_FOLLOW);
            vfs()?
                .look_at(&who, &dir.at, path.as_str()?, follow, |mount, node| {
                    node.ask(false).map_err(fs::status)?;
                    put_status(&me, dir.name.map.as_ref(), mount, node, a.buffer)
                })
                .map_err(fs::status)??;
            answer(label, 0, [0; 8])
        }
        directory::SET_TIMES => {
            let a = directory::SetTimesArgs::decode(args)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let dir = directory_of(found, needs_to_change(user, found, path.as_str()? == "."))?;
            let who = who(&me, found.cap.rights(), dir)?;
            let at = resolve(&who, &dir.at, path.as_str()?, a.flags)?;
            set_times(&who, &at, a.accessed, a.modified)?;
            if notify::watched() {
                notices::changed(vfs()?, &who, dir, path.as_str()?, &at, IN_ATTRIB);
            }
            answer(label, 0, [0; 8])
        }
        directory::SET_ACCESS => {
            let a = directory::SetAccessArgs::decode(args)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let dir = directory_of(found, needs_to_change(user, found, path.as_str()? == "."))?;
            let who = who(&me, found.cap.rights(), dir)?;
            let at = resolve(&who, &dir.at, path.as_str()?, a.flags)?;
            set_access(&me, &who, &at, a.owner, a.group, a.mode)?;
            if notify::watched() {
                notices::changed(vfs()?, &who, dir, path.as_str()?, &at, IN_ATTRIB);
            }
            answer(label, 0, [0; 8])
        }
        directory::SET_SIZE => {
            let a = directory::SetSizeArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let who = who(&me, found.cap.rights(), dir)?;
            let at = vfs()?.resolve(&who, &dir.at, path.as_str()?).map_err(fs::status)?;
            // In Linux's order: what the file is, then whether the caller
            // may write it, then whether its filesystem may change.
            match at.node.kind() {
                Kind::File => {}
                Kind::Directory => return Err(FileError::IsDirectory.status(0)),
                _ => return Err(error(Kernel::InvalidArgument)),
            }
            who.check(&*at.node, want::WRITE).map_err(fs::status)?;
            at.writable().map_err(fs::status)?;
            // A writer for the cut, as an open with O_TRUNC takes: ETXTBSY
            // while programs share the file's pages (ADR 0658).
            let writer = Writer::of(&at.node).map_err(fs::status)?;
            grows_within_file_size(user, &at.node, a.size)?;
            at.contents_change(who.inside.is_some()).map_err(fs::status)?;
            at.node.set_size(a.size).map_err(fs::status)?;
            drop(writer);
            if notify::watched() {
                notices::changed(vfs()?, &who, dir, path.as_str()?, &at, IN_MODIFY);
            }
            answer(label, 0, [0; 8])
        }
        directory::MAKE_LINK => {
            let a = directory::MakeLinkArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let (mut path, mut target) = (Path::Empty, Path::Empty);
            let (path, target) = (path.take(a.path, paths)?, target.take(a.target, paths)?);
            let access = made_access(&dir.name, 0o777)?;
            let who = who(&me, found.cap.rights(), dir)?;
            vfs()?
                .make_link(&who, &dir.at, path.as_str()?, target.as_target()?, access)
                .map_err(refused_as_not_permitted)?;
            if notify::watched() {
                notices::made(vfs()?, &who, &dir.at, path.as_str()?, false);
            }
            answer(label, 0, [0; 8])
        }
        directory::LINK => {
            let a = directory::LinkArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let (to_rights, to_dir) = other_directory(cspace, a.to_dir, Rights::WRITE)?;
            let (mut from, mut to) = (Path::Empty, Path::Empty);
            let (from, to) = (from.take(a.path, paths)?, to.take(a.to, paths)?);
            let follow = a.flags.contains(LinkFlags::FOLLOW);
            let (who, to_who) = (who(&me, found.cap.rights(), dir)?, who(&me, to_rights, &to_dir)?);
            vfs()?
                .link(&who, &dir.at, from.as_str()?, &to_who, &to_dir.at, to.as_str()?, follow)
                .map_err(refused_as_not_permitted)?;
            if notify::watched() {
                let old = (&who, &dir.at, from.as_str()?);
                let new = (&to_who, &to_dir.at, to.as_str()?);
                notices::linked(vfs()?, old, new, follow);
            }
            answer(label, 0, [0; 8])
        }
        directory::MAKE_NODE => {
            let a = directory::MakeNodeArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let kind = match a.kind {
                FileKind::File => Kind::File,
                FileKind::Pipe => Kind::Pipe,
                FileKind::CharDevice => Kind::CharDevice,
                FileKind::BlockDevice => Kind::BlockDevice,
                FileKind::Socket => Kind::Socket,
                _ => return Err(error(Kernel::InvalidArgument)),
            };
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let access = made_access(&dir.name, a.mode)?;
            let who = making(user, who(&me, found.cap.rights(), dir)?);
            vfs()?
                .make_node(&who, &dir.at, path.as_str()?, kind, a.device, access)
                .map_err(refused_as_not_permitted)?;
            if notify::watched() {
                notices::made(vfs()?, &who, &dir.at, path.as_str()?, false);
            }
            answer(label, 0, [0; 8])
        }
        directory::MAKE_SUBVOLUME => {
            let a = directory::MakeSubvolumeArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let who = who(&me, found.cap.rights(), dir)?;
            vfs()?.make_subvolume(&who, &dir.at, path.as_str()?).map_err(fs::status)?;
            answer(label, 0, [0; 8])
        }
        directory::SNAPSHOT => {
            let a = directory::SnapshotArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let (to_rights, to_dir) = other_directory(cspace, a.to_dir, Rights::WRITE)?;
            let (mut from, mut to) = (Path::Empty, Path::Empty);
            let (from, to) = (from.copy(a.path)?, to.copy(a.to)?);
            let (who, to_who) = (who(&me, found.cap.rights(), dir)?, who(&me, to_rights, &to_dir)?);
            let (from, to) = (from.as_str()?, to.as_str()?);
            vfs()?
                .snapshot(&who, &dir.at, from, &to_who, &to_dir.at, to, a.read_only)
                .map_err(fs::status)?;
            answer(label, 0, [0; 8])
        }
        directory::REMOVE_SUBVOLUME => {
            let a = directory::RemoveSubvolumeArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let who = who(&me, found.cap.rights(), dir)?;
            vfs()?.remove_subvolume(&who, &dir.at, path.as_str()?).map_err(fs::status)?;
            answer(label, 0, [0; 8])
        }
        directory::SUBVOLUME => subvolume_method(found, label, args),
        directory::COMPARE => compare_method(user, found, label, args),
        directory::MARK_RECEIVED => mark_received_method(found, label, args),
        directory::SCRUB => {
            let a = directory::ScrubArgs::decode(args)?;
            // Mending writes to the disk.
            let dir = directory_of(found, if a.repair { Rights::WRITE } else { Rights::READ })?;
            let (address, len) = user_range(a.buffer)?;
            if len < directory::ScrubProgress::SIZE {
                return Err(error(Kernel::InvalidArgument));
            }
            let mount = &dir.at.mount;
            if a.repair && mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            let counts = mount.fs.scrub(a.repair).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            put_scrub(&counts, UserOut { address, len })?;
            answer(label, 0, [0; 8])
        }
        directory::REPLACE_DISK => {
            let a = directory::ReplaceDiskArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (address, len) = user_range(a.buffer)?;
            if len < directory::ScrubProgress::SIZE {
                return Err(error(Kernel::InvalidArgument));
            }
            let (_, file) = objects::file(cspace, a.device, Rights::READ.union(Rights::WRITE))?;
            let device = file
                .at
                .node
                .block_device()
                .ok_or_else(|| fs::status(radix_vfs::Error::NotBlockDevice))?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            let counts = fs::replace_disk(&mount.fs, a.devid, device).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            put_scrub(&counts, UserOut { address, len })?;
            answer(label, 0, [0; 8])
        }
        directory::TRIM => {
            let a = directory::TrimArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let trimmed = dir.at.mount.fs.trim(a.minimum).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            let results = directory::TrimResults { trimmed };
            answer(label, directory::TrimResults::WORDS, results.encode())
        }
        directory::ADD_DISK => {
            let a = directory::AddDiskArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (_, file) = objects::file(cspace, a.device, Rights::READ.union(Rights::WRITE))?;
            let device = file
                .at
                .node
                .block_device()
                .ok_or_else(|| fs::status(radix_vfs::Error::NotBlockDevice))?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            let devid = fs::add_disk(&mount.fs, device).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            let results = directory::AddDiskResults { devid };
            answer(label, directory::AddDiskResults::WORDS, results.encode())
        }
        directory::REMOVE_DISK => {
            let a = directory::RemoveDiskArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            mount.fs.remove_disk(a.devid).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            answer(label, 0, [0; 8])
        }
        directory::RESIZE_DISK => {
            let a = directory::ResizeDiskArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            let size = fs::resize_disk(&mount.fs, a.devid, a.size).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            let results = directory::ResizeDiskResults { size };
            answer(label, directory::ResizeDiskResults::WORDS, results.encode())
        }
        directory::BALANCE => {
            let a = directory::BalanceArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            let kinds = a.kinds;
            let args = |on, soft, convert| radix_vfs::BalanceArgs {
                on: kinds.contains(on),
                convert,
                soft: kinds.contains(soft),
            };
            use directory::BalanceKinds as K;
            let plan = radix_vfs::Balance {
                data: args(K::DATA, K::SOFT_DATA, a.convert_data),
                metadata: args(K::METADATA, K::SOFT_METADATA, a.convert_metadata),
                system: args(K::SYSTEM, K::SOFT_SYSTEM, a.convert_system),
            };
            let done = mount.fs.balance(&plan).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            let results =
                directory::BalanceResults { considered: done.considered, moved: done.moved };
            answer(label, directory::BalanceResults::WORDS, results.encode())
        }
        directory::QUOTA => {
            let a = directory::QuotaArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            mount.fs.quota(a.enable).map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            answer(label, 0, [0; 8])
        }
        directory::QGROUPS => {
            let a = directory::QgroupsArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let (address, len) = user_range(a.buffer)?;
            let groups = dir.at.mount.fs.qgroups().map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            use directory::Qgroup as Q;
            let mut out = UserOut { address, len };
            for (n, group) in groups.iter().take(len / Q::SIZE).enumerate() {
                let mut bytes = [0u8; Q::SIZE];
                for (at, value) in [
                    (Q::OFFSET_ID, group.id),
                    (Q::OFFSET_REFERENCED, group.referenced),
                    (Q::OFFSET_EXCLUSIVE, group.exclusive),
                    (Q::OFFSET_MAX_REFERENCED, group.max_referenced),
                    (Q::OFFSET_MAX_EXCLUSIVE, group.max_exclusive),
                ] {
                    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
                }
                out.put(n * Q::SIZE, &bytes).map_err(fs::status)?;
            }
            let results = directory::QgroupsResults { count: groups.len() as u64 };
            answer(label, directory::QgroupsResults::WORDS, results.encode())
        }
        directory::LIMIT_QGROUP => {
            let a = directory::LimitQgroupArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let mount = &dir.at.mount;
            if mount.read_only() {
                return Err(fs::status(radix_vfs::Error::ReadOnly));
            }
            let limit = mount.fs.limit_qgroup(a.id, a.max_referenced, a.max_exclusive);
            limit.map_err(|err| match err {
                radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
                err => fs::status(err),
            })?;
            answer(label, 0, [0; 8])
        }
        directory::READ_LINK => {
            let a = directory::ReadLinkArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let (address, len) = user_range(a.buffer)?;
            let mut out = UserOut { address, len };
            let who = who(&me, found.cap.rights(), dir)?;
            let len =
                vfs()?.read_link(&who, &dir.at, path.as_str()?, &mut out).map_err(fs::status)?;
            let results = directory::ReadLinkResults { len: len as u64 };
            answer(label, directory::ReadLinkResults::WORDS, results.encode())
        }
        directory::REAL_PATH => {
            let a = directory::RealPathArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let (address, len) = user_range(a.buffer)?;
            let mut out = UserOut { address, len };
            let who = who(&me, found.cap.rights(), dir)?;
            let len =
                vfs()?.real_path(&who, &dir.at, path.as_str()?, &mut out).map_err(fs::status)?;
            let results = directory::RealPathResults { len: len as u64 };
            answer(label, directory::RealPathResults::WORDS, results.encode())
        }
        directory::ENTER => {
            let a = directory::EnterArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let (address, len) = user_range(a.buffer)?;
            let who = who(&me, found.cap.rights(), dir)?;
            // Made in the kernel's memory, so that the working directory
            // noted is the one the walk found, whatever the caller's
            // memory holds by then.
            let room = len.min(PATH_MAX);
            let mut real = radix_mm::bytes::zeroed(room, HEAP.with(Flags::MAY_SLEEP))
                .map_err(|_| error(Kernel::NoMemory))?;
            let found = vfs()?
                .enter(&who, &dir.at, path.as_str()?, &mut SliceMut(&mut real))
                .map_err(fs::status)?;
            if found > room {
                return Err(fs::status(radix_vfs::Error::NameTooLong));
            }
            if !Arch::copy_to_user(address, &real[..found]) {
                return Err(error(Kernel::BadAddress));
            }
            if !super::posix::enter_directory(&user.process, &real[..found]) {
                return Err(error(Kernel::NoMemory));
            }
            let results = directory::EnterResults { len: found as u64 };
            answer(label, directory::EnterResults::WORDS, results.encode())
        }
        directory::MOUNT | directory::MOUNT_OWNED => mount_method(user, found, label, args),
        directory::MOUNT_FUSE => mount_fuse_method(user, found, label, args),
        directory::SERVE_FUSE => serve_fuse_method(user, found, label, args),
        directory::MEMORY_FILESYSTEM => memory_filesystem_method(user, found, label, args),
        directory::TEMPORARY_FILESYSTEM => temporary_filesystem_method(user, found, label, args),
        directory::MAP_OWNERS => map_owners_method(user, found, label, args),
        directory::WITHOUT_SOCKETS => without_sockets_method(user, found, label, args),
        directory::UNMOUNT => {
            let a = directory::UnmountArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            if dir.at.in_view() {
                return Err(Kernel::NotSupported.status(0));
            }
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let who = who(&me, found.cap.rights(), dir)?;
            vfs()?.unmount(&who, &dir.at, path.as_str()?).map_err(fs::status)?;
            // Whoever keeps up with the devices keeps up with what is
            // mounted from them too, as volumed(8) does ([`mounted`]).
            fs::device_changes::changed();
            answer(label, 0, [0; 8])
        }
        directory::SYNC => {
            directory::SyncArgs::decode(args)?;
            let dir = directory_of(found, Rights::NONE)?;
            // The tree's root's are every filesystem, and a view's those it
            // shows.
            vfs()?.sync_at(&dir.at).map_err(fs::status)?;
            answer(label, 0, [0; 8])
        }
        directory::INFO => {
            directory::InfoArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            answer(label, directory::InfoResults::WORDS, filesystem_info(&dir.at).encode())
        }
        directory::BIND_SOCKET => {
            let a = directory::BindSocketArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let (_, file) = objects::file(cspace, a.socket, Rights::WRITE)?;
            let socket = file.socket().ok_or(error(Kernel::NotSocket))?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let mut name = Path::Empty;
            let name = name.take(a.name, paths)?;
            let name = socket::Name::of(name.bytes()).ok_or(Kernel::InvalidArgument.status(2))?;
            let access = made_access(&dir.name, 0o777)?;
            let who = making(user, who(&me, found.cap.rights(), dir)?);
            socket::bind(socket, vfs()?, &who, &dir.at, path.as_str()?, name, access)?;
            if notify::watched() {
                notices::made(vfs()?, &who, &dir.at, path.as_str()?, false);
            }
            answer(label, 0, [0; 8])
        }
        directory::CONNECT_SOCKET => {
            let a = directory::ConnectSocketArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let (_, file) = objects::file(cspace, a.socket, Rights::WRITE)?;
            let socket = file.socket().ok_or(error(Kernel::NotSocket))?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let who = who(&me, found.cap.rights(), dir)?;
            let named = socket_at(&who, dir, path)?;
            let non_blocking = file.description().non_blocking;
            socket::connect(socket, &named, &user.process, non_blocking)?;
            answer(label, 0, [0; 8])
        }
        directory::SEND_DATAGRAM => {
            let a = directory::SendDatagramArgs::decode(args)?;
            let mut path = Path::Empty;
            let path = path.take(a.path, paths)?;
            let (address, len) = user_range(a.data)?;
            let data = UserIn { address, len };
            let files = || files_to_send(user, a.slots);
            let count = send_datagram_of(user, found, path, a.socket, &data, files, a.flags)?;
            let results = directory::SendDatagramResults { count };
            answer(label, directory::SendDatagramResults::WORDS, results.encode())
        }
        directory::CHECK_ACCESS => {
            check_access_as(&me, found, args, paths)?;
            answer(label, 0, [0; 8])
        }
        directory::MAKE_VIEW
        | directory::ATTACH
        | directory::ATTACH_LINK
        | directory::ATTACH_NAMES
        | directory::ATTACH_UNDER => view_method(user, found, label, args),
        directory::COPY_VIEW
        | directory::DETACH
        | directory::ATTACH_OVER
        | directory::MAKE_VIEW_AS => view_stack_method(user, found, label, args),
        file::LOCK | file::LOCK_HOLDER => {
            lock_method(user, found, ObjectKind::Directory, label, args)
        }
        directory::GET_ATTRIBUTE
        | directory::SET_ATTRIBUTE
        | directory::LIST_ATTRIBUTES
        | directory::REMOVE_ATTRIBUTE
        | file::GET_ATTRIBUTE
        | file::SET_ATTRIBUTE
        | file::LIST_ATTRIBUTES
        | file::REMOVE_ATTRIBUTE => attribute_method(user, found, label, args),
        directory::IPC_GET
        | directory::IPC_STATUS
        | directory::IPC_SET
        | directory::IPC_REMOVE
        | directory::IPC_ATTACH
        | directory::SEMAPHORE_OPERATE
        | directory::SEMAPHORE_CONTROL
        | directory::SEMAPHORE_VALUES
        | directory::SET_SEMAPHORE_VALUES => ipc_method(user, found, label, args),
        directory::IPC_RECORDS | directory::IPC_RESTORE => {
            ipc_checkpoint_method(user, found, label, args)
        }
        directory::PTS_INSTANCE => pts_instance_method(user, found, label, args),
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The System V objects of the memory filesystem whose root `path`,
/// beneath the directory `found` designates with the rights `needs`, leads
/// to (ADR 0490), and who the call acts for: not_supported if it leads to
/// nothing, or to no memory filesystem's root.
fn ipc_of<'a>(
    me: &'a Caller,
    found: &'a Found,
    needs: Rights,
    path: UserBuffer,
    paths: Paths<'_>,
) -> Result<(crate::fs::shm::ipc::IpcRef, Who<'a>)> {
    let dir = directory_of(found, needs)?;
    let mut copied = Path::Empty;
    let path = copied.take(path, paths)?;
    let who = who(me, found.cap.rights(), dir)?;
    let at = match vfs()?.resolve(&who, &dir.at, path.as_str()?) {
        Ok(at) => at,
        Err(radix_vfs::Error::NotFound) => return Err(Kernel::NotSupported.status(0)),
        Err(err) => return Err(fs::status(err)),
    };
    let ipc = crate::fs::shm::ipc_of(&at.node).ok_or(Kernel::NotSupported.status(0))?;
    Ok((ipc, who))
}

/// Runs `f` on the System V objects of the memory filesystem the first of
/// `paths`, in the kernel's memory, leads to beneath the directory `found`
/// designates with the rights `needs`, with who the call acts for:
/// [`ipc_of`] for the Linux table's System V calls (ADR 0634), which call
/// the objects themselves, as Linux's commands and records are not
/// radix-directory(2)'s. not_supported if none leads to one.
pub(super) fn ipc_given<T>(
    found: &Found,
    needs: Rights,
    paths: &[&[u8]],
    f: impl FnOnce(&crate::fs::shm::ipc::IpcRef, &radix_posix::ipc::Caller<'_>) -> Result<T>,
) -> Result<T> {
    let me = Caller::new();
    let none = Kernel::NotSupported.status(0);
    for index in 0..paths.len() {
        let path = UserBuffer { address: index as u64, len: 0 };
        match ipc_of(&me, found, needs, path, Paths::Given(paths)) {
            Ok((ipc, who)) => return f(&ipc, &ipc_caller(&who)),
            Err(status) if status == none => {}
            Err(status) => return Err(status),
        }
    }
    Err(none)
}

/// [`ipc_given`], for the System V objects `ipc` holds, a place of the
/// process's own that `unshare` or `setns` gave it: who the call acts for
/// is the directory `found` designates, with the rights `needs`.
pub(super) fn ipc_given_to<T>(
    found: &Found,
    needs: Rights,
    ipc: &crate::fs::shm::ipc::IpcRef,
    f: impl FnOnce(&crate::fs::shm::ipc::IpcRef, &radix_posix::ipc::Caller<'_>) -> Result<T>,
) -> Result<T> {
    let me = Caller::new();
    let dir = directory_of(found, needs)?;
    let who = who(&me, found.cap.rights(), dir)?;
    f(ipc, &ipc_caller(&who))
}

/// The System V objects of the memory filesystem the first of `paths`
/// leads to beneath `root`, a directory file, for the id a namespace link
/// shows: found as the name `root` acts for walks, and none if no path
/// leads to one.
pub(crate) fn ipc_under(root: &FileObject, paths: &[&[u8]]) -> Option<crate::fs::shm::ipc::IpcRef> {
    let who = root.name.who(false)?;
    let vfs = vfs().ok()?;
    paths.iter().find_map(|path| {
        let at = vfs.resolve(&who, &root.at, core::str::from_utf8(path).ok()?).ok()?;
        crate::fs::shm::ipc_of(&at.node)
    })
}

/// `shmat`'s second half: maps the segment `attachment` holds in `space`
/// with `access`, at `address` (over what is mapped there if `replace`),
/// or where there is room for 0, and returns where. For
/// radix-directory(2)'s `ipc_attach` and the Linux table's `shmat` (ADR
/// 0634).
pub(super) fn map_segment(
    space: &crate::user::memory::SpaceRef,
    attachment: crate::fs::shm::ipc::Attachment,
    access: radix_hal::UserAccess,
    address: u64,
    replace: bool,
) -> Result<u64> {
    use crate::user::memory::{Anon, Placement};
    let segment = attachment.segment().clone();
    let placement = match address {
        0 => Placement::Hint(0),
        at if replace => Placement::Fixed(at),
        at => Placement::FixedNoReplace(at),
    };
    let anon = Anon {
        access: Some(access),
        shared: Some(segment.shared().clone()),
        file: None,
        read_only: !matches!(access, radix_hal::UserAccess::ReadWrite),
        segment: Some(attachment),
    };
    space.map_anonymous_at(segment.pages(), anon, placement, 0)
}

/// Who a System V call acts for, as `radix_posix::ipc` checks it.
fn ipc_caller<'a>(who: &Who<'a>) -> radix_posix::ipc::Caller<'a> {
    radix_posix::ipc::Caller {
        user: who.user,
        group: who.group,
        groups: who.groups,
        bypass: who.bypass,
    }
}

/// Copies the caller's `buffer` of at most `max` bytes in.
fn copy_in(buffer: UserBuffer, max: u64) -> Result<alloc::vec::Vec<u8, radix_mm::Kmalloc>> {
    if buffer.len > max {
        return Err(error(Kernel::ArgumentsTooLong));
    }
    if !radix_ipc::range::user_bytes(buffer.address, buffer.len) {
        return Err(error(Kernel::BadAddress));
    }
    let mut bytes = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    bytes.try_reserve_exact(buffer.len as usize).map_err(|_| error(Kernel::NoMemory))?;
    while bytes.len() < buffer.len as usize {
        // Room was reserved above.
        let _ = bytes.push_within_capacity(0);
    }
    if !Arch::copy_from_user(&mut bytes, buffer.address) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(bytes)
}

/// `subvolume` (ADR 0461), out of [`directory_method`]: what Btrfs keeps
/// of the subvolume a path leads to, written as a SubvolumeInfo and its
/// name.
#[inline(never)]
fn subvolume_method(found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    let a = directory::SubvolumeArgs::decode(args)?;
    let dir = directory_of(found, Rights::READ)?;
    let (address, len) = user_range(a.buffer)?;
    if len < directory::SubvolumeInfo::SIZE {
        return Err(error(Kernel::InvalidArgument));
    }
    let mut path = Path::Empty;
    let path = path.copy(a.path)?;
    let who = who(&me, found.cap.rights(), dir)?;
    let info = vfs()?
        .look_at(&who, &dir.at, path.as_str()?, true, |_, node| node.subvolume())
        .map_err(fs::status)?
        .map_err(|err| match err {
            radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
            err => fs::status(err),
        })?;
    put_subvolume(&info, UserOut { address, len })?;
    answer(label, 0, [0; 8])
}

/// The most `compare` gathers in one call: the records are kept in the
/// kernel while the walk holds the filesystem's transaction, and copied
/// out after it.
const COMPARE_MAX: usize = 256 << 10;

/// The NotSupported of a filesystem with no subvolumes is the kernel's
/// not_supported, not a file's.
fn subvolume_status(err: radix_vfs::Error) -> radix_abi::Status {
    match err {
        radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
        err => fs::status(err),
    }
}

/// `compare` (ADR 0462), out of [`directory_method`]: the items two
/// read-only subvolumes' trees differ by, or one's items, written as
/// TreeItem records.
#[inline(never)]
fn compare_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    use directory::TreeItem as T;
    let a = directory::CompareArgs::decode(args)?;
    let dir = directory_of(found, Rights::READ)?;
    let parent = match a.parent {
        radix_abi::endpoint::NO_SLOT => None,
        slot => Some(objects::directory(user.cspace, slot, Rights::READ)?),
    };
    // What every file holds, as Linux's send needs CAP_SYS_ADMIN for.
    let bypass = found.cap.rights().contains(Rights::BYPASS)
        && parent.as_ref().is_none_or(|(cap, _)| cap.rights().contains(Rights::BYPASS));
    if !bypass {
        return Err(fs::status(radix_vfs::Error::NotPermitted));
    }
    let range = tree_range(a.range)?;
    let (address, len) = user_range(a.buffer)?;
    let room = len.min(COMPARE_MAX);
    let mut records = radix_mm::bytes::zeroed(room, HEAP.with(Flags::MAY_SLEEP))
        .map_err(|_| error(Kernel::NoMemory))?;
    let mut used = 0usize;
    let mut path = Path::Empty;
    let path = path.copy(a.path)?;
    let who = who(&me, found.cap.rights(), dir)?;
    let mut count = 0u32;
    let done = vfs()?
        .compare(
            &who,
            &dir.at,
            path.as_str()?,
            parent.as_ref().map(|p| &p.1.at),
            &range,
            &mut |item| {
                let (old, new) = (item.old.unwrap_or(&[]), item.new.unwrap_or(&[]));
                let size = (T::SIZE + old.len() + new.len()).next_multiple_of(8);
                if used + size > room {
                    return false;
                }
                let change = match (item.old, item.new) {
                    (None, _) => directory::TREE_ITEM_ADDED,
                    (_, None) => directory::TREE_ITEM_REMOVED,
                    _ => directory::TREE_ITEM_CHANGED,
                };
                let mut header = [0u8; T::SIZE];
                header[T::OFFSET_OBJECTID..][..8].copy_from_slice(&item.key.objectid.to_le_bytes());
                header[T::OFFSET_OFFSET..][..8].copy_from_slice(&item.key.offset.to_le_bytes());
                header[T::OFFSET_KIND] = item.key.kind;
                header[T::OFFSET_CHANGE] = change;
                header[T::OFFSET_OLD_LENGTH..][..4]
                    .copy_from_slice(&(old.len() as u32).to_le_bytes());
                header[T::OFFSET_NEW_LENGTH..][..4]
                    .copy_from_slice(&(new.len() as u32).to_le_bytes());
                // Within the room checked above; the padding is already zero.
                let record = &mut records[used..used + size];
                record[..T::SIZE].copy_from_slice(&header);
                record[T::SIZE..][..old.len()].copy_from_slice(old);
                record[T::SIZE + old.len()..][..new.len()].copy_from_slice(new);
                used += size;
                count += 1;
                true
            },
        )
        .map_err(subvolume_status)?;
    // Not even one record fits.
    if count == 0 && !done {
        return Err(error(Kernel::InvalidArgument));
    }
    UserOut { address, len }.put(0, &records[..used]).map_err(fs::status)?;
    let results = directory::CompareResults { count, used: used as u64, done };
    answer(label, directory::CompareResults::WORDS, results.encode())
}

/// The TreeRange in the caller's `buffer`, for `compare`.
fn tree_range(buffer: UserBuffer) -> Result<radix_vfs::TreeRange> {
    use directory::TreeRange as R;
    if buffer.len != R::SIZE as u64 {
        return Err(error(Kernel::InvalidArgument));
    }
    let bytes = copy_in(buffer, R::SIZE as u64)?;
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]));
    let key = |objectid: usize, kind: usize, offset: usize| radix_vfs::TreeKey {
        objectid: word(objectid),
        kind: bytes[kind],
        offset: word(offset),
    };
    Ok(radix_vfs::TreeRange {
        start: key(R::OFFSET_START_OBJECTID, R::OFFSET_START_KIND, R::OFFSET_START_OFFSET),
        end: key(R::OFFSET_END_OBJECTID, R::OFFSET_END_KIND, R::OFFSET_END_OFFSET),
    })
}

/// `mark_received` (ADR 0462), out of [`directory_method`].
#[inline(never)]
fn mark_received_method(found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    let a = directory::MarkReceivedArgs::decode(args)?;
    let dir = directory_of(found, Rights::WRITE)?;
    if a.uuid.len != 16 {
        return Err(error(Kernel::InvalidArgument));
    }
    let bytes = copy_in(a.uuid, 16)?;
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&bytes);
    let mut path = Path::Empty;
    let path = path.copy(a.path)?;
    let who = who(&me, found.cap.rights(), dir)?;
    vfs()?
        .mark_received(&who, &dir.at, path.as_str()?, &uuid, a.sent_transaction, a.sent)
        .map_err(subvolume_status)?;
    answer(label, 0, [0; 8])
}

/// System V IPC's methods (ADR 0490), out of [`directory_method`]:
/// `shmget`, `semget`, `shmctl`, `semctl`, `shmat` and `semop`, on the
/// objects of the memory filesystem a path leads to.
#[inline(never)]
fn ipc_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    use crate::fs::shm::ipc::{Command, Kind as Object};
    use radix_abi::address_space::PAGE_SIZE;
    use radix_abi::directory::{AttachFlags, IpcFlags, IpcKind, SemaphoreCommand};
    use radix_posix::ipc::{Operation, SEMOPM};

    let object = |kind: IpcKind| match kind {
        IpcKind::Segment => Object::Segment,
        IpcKind::Semaphores => Object::Semaphores,
    };
    let read_write = Rights::READ.union(Rights::WRITE);
    let pid = user.process.number();
    match label {
        directory::IPC_GET => {
            let a = directory::IpcGetArgs::decode(args)?;
            let create = a.flags.contains(IpcFlags::CREATE);
            let exclusive = a.flags.contains(IpcFlags::EXCLUSIVE);
            let (ipc, who) = ipc_of(
                &me,
                found,
                if create { read_write } else { Rights::READ },
                a.path,
                Paths::Caller,
            )?;
            let caller = ipc_caller(&who);
            let id = match object(a.kind) {
                Object::Segment => {
                    ipc.get_segment(&caller, pid, a.key, a.size, create, exclusive, a.mode)?
                }
                Object::Semaphores => {
                    ipc.get_set(&caller, a.key, a.size, create, exclusive, a.mode)?
                }
            };
            let results = directory::IpcGetResults { id };
            answer(label, directory::IpcGetResults::WORDS, results.encode())
        }
        directory::IPC_STATUS => {
            use directory::IpcStatus as S;
            let a = directory::IpcStatusArgs::decode(args)?;
            let (ipc, who) = ipc_of(&me, found, Rights::READ, a.path, Paths::Caller)?;
            let (address, len) = user_range(a.buffer)?;
            if len < S::SIZE {
                return Err(error(Kernel::InvalidArgument));
            }
            let status = ipc.status(Some(&ipc_caller(&who)), object(a.kind), a.id)?;
            let mode = u32::from(status.perm.mode) | if status.removed { 0o1000 } else { 0 };
            let mut bytes = [0u8; S::SIZE];
            bytes[S::OFFSET_KEY..S::OFFSET_KEY + 4].copy_from_slice(&status.perm.key.to_le_bytes());
            for (at, value) in [
                (S::OFFSET_ID, status.id),
                (S::OFFSET_OWNER, status.perm.owner),
                (S::OFFSET_GROUP, status.perm.group),
                (S::OFFSET_CREATOR, status.perm.creator),
                (S::OFFSET_CREATOR_GROUP, status.perm.creator_group),
                (S::OFFSET_MODE, mode),
            ] {
                bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            for (at, value) in [
                (S::OFFSET_SIZE, status.size),
                (S::OFFSET_ATTACHED, status.attached),
                (S::OFFSET_CREATOR_PID, status.creator_pid),
                (S::OFFSET_LAST_PID, status.last_pid),
                (S::OFFSET_USED, status.used),
                (S::OFFSET_DETACHED, status.detached),
                (S::OFFSET_CHANGED, status.changed),
            ] {
                bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
            }
            UserOut { address, len }.put(0, &bytes).map_err(fs::status)?;
            answer(label, 0, [0; 8])
        }
        directory::IPC_SET => {
            let a = directory::IpcSetArgs::decode(args)?;
            let (ipc, who) = ipc_of(&me, found, read_write, a.path, Paths::Caller)?;
            let caller = ipc_caller(&who);
            ipc.set_owner(&caller, object(a.kind), a.id, a.owner, a.group, a.mode)?;
            answer(label, 0, [0; 8])
        }
        directory::IPC_REMOVE => {
            let a = directory::IpcRemoveArgs::decode(args)?;
            let (ipc, who) = ipc_of(&me, found, read_write, a.path, Paths::Caller)?;
            ipc.remove(&ipc_caller(&who), object(a.kind), a.id)?;
            answer(label, 0, [0; 8])
        }
        directory::IPC_ATTACH => {
            let a = directory::IpcAttachArgs::decode(args)?;
            let read_only = a.flags.contains(AttachFlags::READ_ONLY);
            let access = match (read_only, a.flags.contains(AttachFlags::EXECUTE)) {
                (true, false) => radix_hal::UserAccess::Read,
                (true, true) => radix_hal::UserAccess::ReadExecute,
                (false, false) => radix_hal::UserAccess::ReadWrite,
                // Write and execute never together.
                (false, true) => return Err(Kernel::InvalidArgument.status(4)),
            };
            if access == radix_hal::UserAccess::ReadExecute {
                user.process.check_makes_code()?;
            }
            if !a.address.is_multiple_of(PAGE_SIZE) {
                return Err(Kernel::InvalidArgument.status(3));
            }
            let (ipc, who) = ipc_of(
                &me,
                found,
                if read_only { Rights::READ } else { read_write },
                a.path,
                Paths::Caller,
            )?;
            let (_, space) = objects::space(user.cspace, a.space, Rights::CONTROL)?;
            let attachment = ipc.attach(&ipc_caller(&who), pid, a.id, !read_only)?;
            let replace = a.flags.contains(AttachFlags::REPLACE);
            let address = map_segment(&space, attachment, access, a.address, replace)?;
            let results = directory::IpcAttachResults { address };
            answer(label, directory::IpcAttachResults::WORDS, results.encode())
        }
        directory::SEMAPHORE_OPERATE => {
            let a = directory::SemaphoreOperateArgs::decode(args)?;
            let size = directory::SemaphoreOperation::SIZE as u64;
            if a.operations.len == 0 || !a.operations.len.is_multiple_of(size) {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let bytes = copy_in(a.operations, SEMOPM as u64 * size)?;
            let mut ops = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            ops.try_reserve_exact(bytes.len() / size as usize)
                .map_err(|_| error(Kernel::NoMemory))?;
            for chunk in bytes.as_chunks::<{ Operation::SIZE }>().0 {
                // Room was reserved above.
                let _ = ops.push_within_capacity(Operation::from_bytes(*chunk));
            }
            let alters = ops.iter().any(|op| op.op != 0);
            let (ipc, who) = ipc_of(
                &me,
                found,
                if alters { read_write } else { Rights::READ },
                a.path,
                Paths::Caller,
            )?;
            let deadline =
                (a.timeout_ns != 0).then(|| crate::sched::now_ns().saturating_add(a.timeout_ns));
            ipc.operate(&ipc_caller(&who), pid, a.id, &ops, deadline, || {
                user.process.note_sem_undo();
            })?;
            answer(label, 0, [0; 8])
        }
        directory::SEMAPHORE_CONTROL => {
            let a = directory::SemaphoreControlArgs::decode(args)?;
            let (command, needs) = match a.command {
                SemaphoreCommand::GetValue => (Command::Value, Rights::READ),
                SemaphoreCommand::SetValue => (Command::SetValue(a.value), read_write),
                SemaphoreCommand::GetPid => (Command::Pid, Rights::READ),
                SemaphoreCommand::GetWaiting => (Command::Waiting, Rights::READ),
                SemaphoreCommand::GetZeroWaiting => (Command::ZeroWaiting, Rights::READ),
            };
            let (ipc, who) = ipc_of(&me, found, needs, a.path, Paths::Caller)?;
            let value = ipc.control(&ipc_caller(&who), pid, a.id, a.number, command)?;
            let results = directory::SemaphoreControlResults { value };
            answer(label, directory::SemaphoreControlResults::WORDS, results.encode())
        }
        directory::SEMAPHORE_VALUES => {
            let a = directory::SemaphoreValuesArgs::decode(args)?;
            let (ipc, who) = ipc_of(&me, found, Rights::READ, a.path, Paths::Caller)?;
            let (address, len) = user_range(a.values)?;
            let fits = (len / 2).min(ipc.count(a.id)?);
            let mut values = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            values.try_reserve_exact(fits).map_err(|_| error(Kernel::NoMemory))?;
            while values.len() < fits {
                // Room was reserved above.
                let _ = values.push_within_capacity(0u16);
            }
            let count = ipc.values(&ipc_caller(&who), a.id, &mut values)?;
            let mut out = UserOut { address, len };
            for (i, value) in values.iter().enumerate() {
                out.put(i * 2, &value.to_le_bytes()).map_err(fs::status)?;
            }
            let results = directory::SemaphoreValuesResults { count: count as u32 };
            answer(label, directory::SemaphoreValuesResults::WORDS, results.encode())
        }
        directory::SET_SEMAPHORE_VALUES => {
            let a = directory::SetSemaphoreValuesArgs::decode(args)?;
            let (ipc, who) = ipc_of(&me, found, read_write, a.path, Paths::Caller)?;
            let count = ipc.count(a.id)?;
            if a.values.len != count as u64 * 2 {
                return Err(Kernel::InvalidArgument.status(2));
            }
            let bytes = copy_in(a.values, u64::from(radix_posix::ipc::SEMMSL) * 2)?;
            let mut values = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            values.try_reserve_exact(count).map_err(|_| error(Kernel::NoMemory))?;
            for pair in bytes.as_chunks::<2>().0 {
                // Room was reserved above.
                let _ = values.push_within_capacity(u16::from_le_bytes(*pair));
            }
            ipc.set_values(&ipc_caller(&who), pid, a.id, &values)?;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The most bytes of records one `ipc_records` writes: room for a few of
/// the largest a record may be.
const IPC_RECORDS_MAX: usize = 4 * radix_checkpoint::MAX;

/// A checkpoint's System V methods (ADR 0957), out of
/// [`directory_method`]: `ipc_records` writes a record of each segment
/// and set of the memory filesystem a path leads to, and `ipc_restore`
/// makes one again from its record. Both need the bypass right, which
/// `memory_filesystem` gives the filesystem's maker, a container's
/// runtime: they read and make objects whatever their modes say.
#[inline(never)]
fn ipc_checkpoint_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    use radix_checkpoint::ipc::{IpcKind, IpcRecord};

    let me = Caller::new();
    match label {
        directory::IPC_RECORDS => {
            let a = directory::IpcRecordsArgs::decode(args)?;
            let needs = Rights::READ.union(Rights::BYPASS);
            let (ipc, _) = ipc_of(&me, found, needs, a.path, Paths::Caller)?;
            let len = usize::try_from(a.records.len).unwrap_or(usize::MAX).min(IPC_RECORDS_MAX);
            let mut out = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            out.try_reserve_exact(len).map_err(|_| error(Kernel::NoMemory))?;
            while out.len() < len {
                // Room was reserved above.
                let _ = out.push_within_capacity(0u8);
            }
            let (used, count, next) = ipc.records(a.from, &mut out)?;
            if used > 0
                && (!radix_ipc::range::user_bytes(a.records.address, used as u64)
                    || !Arch::copy_to_user(a.records.address, &out[..used]))
            {
                return Err(error(Kernel::BadAddress));
            }
            let results = directory::IpcRecordsResults { next, count };
            answer(label, directory::IpcRecordsResults::WORDS, results.encode())
        }
        directory::IPC_RESTORE => {
            let a = directory::IpcRestoreArgs::decode(args)?;
            let needs = Rights::WRITE.union(Rights::BYPASS);
            let (ipc, _) = ipc_of(&me, found, needs, a.path, Paths::Caller)?;
            let space = super::numbers::space_at(user, a.numbers, Rights::CONTROL)?;
            let bytes = copy_in(a.record, radix_checkpoint::MAX as u64)?;
            let record =
                IpcRecord::read(&bytes).map_err(|why| Kernel::InvalidArgument.status(why.tag()))?;
            match record.head.kind {
                IpcKind::Segment => {
                    let (_, data) = objects::file(user.cspace, a.data, Rights::READ)?;
                    if data.is_special() || data.at.node.stat().kind != radix_vfs::Kind::File {
                        return Err(error(Kernel::WrongKind));
                    }
                    let pages = record.head.size.div_ceil(radix_abi::address_space::PAGE_SIZE);
                    ipc.restore_segment(&record, |shared| {
                        crate::user::memory::checkpoint::fill_shared(
                            shared,
                            &data.at.node,
                            a.offset,
                            pages,
                        )
                    })?;
                }
                // An undo entry is kept by a process of the container,
                // whose end applies it: one outside the container's
                // numbers is no keeper a restore may give one to.
                IpcKind::Set => ipc.restore_set(&record, |machine| {
                    space.local(machine).and_then(|_| objects::process_by_number(machine))
                })?,
            }
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// `mount` and `mount_owned`, out of [`directory_method`]: Spark's mount of a Btrfs root is
/// the deepest path of the kernel's stack, and it then has this frame
/// instead of the one every directory method shares.
#[inline(never)]
fn mount_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    let cspace = user.cspace;
    let (a, owner) = mount_args(label, args)?;
    let dir = directory_of(found, Rights::CONTROL)?;
    if dir.at.in_view() {
        return Err(Kernel::NotSupported.status(0));
    }
    let read_only = a.flags.contains(MountFlags::READ_ONLY);
    let compress = a.flags.contains(MountFlags::COMPRESS);
    let discard_hibernation = a.flags.contains(MountFlags::DISCARD_HIBERNATION);
    let mut path = Path::Empty;
    let path = path.copy(a.path)?;
    let mut kind = Path::Empty;
    let kind = kind.copy(a.filesystem)?;
    let kind = kind.as_str()?;
    let rw = if read_only { Rights::READ } else { Rights::READ.union(Rights::WRITE) };
    let who = who(&me, found.cap.rights(), dir)?;
    // Only these keep no owners of their own (ADR 1223).
    if owner.is_some() && !matches!(kind, "fat" | "exfat" | "ntfs") {
        return Err(Kernel::InvalidArgument.status(4));
    }
    // A bind mount: the directory in slot `source`, mounted again.
    if kind == "bind" {
        if compress || discard_hibernation {
            return Err(Kernel::InvalidArgument.status(3));
        }
        let (_, from) = other_directory(cspace, a.source, rw)?;
        let mount =
            vfs()?.bind(&who, &dir.at, path.as_str()?, &from.at, read_only).map_err(fs::status)?;
        mounted(mount, true);
        return answer(label, 0, [0; 8]);
    }
    let source = if matches!(kind, "fat" | "exfat" | "btrfs" | "ext4" | "ntfs" | "iso9660" | "udf")
    {
        Some(objects::file(cspace, a.source, rw)?.1)
    } else if a.source != 0 {
        return Err(Kernel::InvalidArgument.status(2));
    } else {
        None
    };
    if compress && kind != "btrfs" || discard_hibernation && kind != "ntfs" {
        return Err(Kernel::InvalidArgument.status(3));
    }
    let flags = fs::Flags { read_only, compress, discard_hibernation, owner };
    let made = fs::make(kind, source.as_ref().map(|s| &s.at.node), flags).map_err(fs::status)?;
    let mount = vfs()?
        .mount(&who, &dir.at, path.as_str()?, made.fs, made.source.as_str(), read_only)
        .map_err(fs::status)?;
    mounted(mount, false);
    answer(label, 0, [0; 8])
}

/// What a `mount` or a `mount_owned` asks: `mount`'s arguments, and the
/// owner the second gives.
fn mount_args(label: u32, args: &[u64; 8]) -> Result<(directory::MountArgs, Option<u32>)> {
    if label == directory::MOUNT {
        return Ok((directory::MountArgs::decode(args)?, None));
    }
    let directory::MountOwnedArgs { path, filesystem, source, flags, owner } =
        directory::MountOwnedArgs::decode(args)?;
    Ok((directory::MountArgs { path, filesystem, source, flags }, Some(owner)))
}

/// `mount_fuse` (ADR 0226): mounts the filesystem a program serves
/// through a connection of `/devices/fuse`. Out of line, as `mount` is.
#[inline(never)]
fn mount_fuse_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    let a = directory::MountFuseArgs::decode(args)?;
    let dir = directory_of(found, Rights::CONTROL)?;
    if dir.at.in_view() {
        return Err(Kernel::NotSupported.status(0));
    }
    if a.flags.contains(MountFlags::COMPRESS) || a.flags.contains(MountFlags::DISCARD_HIBERNATION) {
        return Err(Kernel::InvalidArgument.status(3));
    }
    let read_only = a.flags.contains(MountFlags::READ_ONLY);
    let mut path = Path::Empty;
    let path = path.copy(a.path)?;
    let mut source = Path::Empty;
    let source = source.copy(a.source)?;
    let (_, file) = objects::file(user.cspace, a.connection, Rights::READ.union(Rights::WRITE))?;
    let conn = fs::fuse::channel_of(&file.at.node).ok_or(error(Kernel::WrongKind))?.connection();
    let who = who(&me, found.cap.rights(), dir)?;
    let made = radix_fuse::FuseFs::mount(conn, read_only).map_err(fs::status)?;
    let mount = vfs()?
        .mount(&who, &dir.at, path.as_str()?, made, source.as_source()?, read_only)
        .map_err(fs::status)?;
    mounted(mount, false);
    answer(label, 0, [0; 8])
}

/// `serve_fuse` (ADR 0619): the filesystem a program serves through a
/// connection of `/devices/fuse`, on a mount of its own in no tree, as a
/// resource domain's `/processes` is, with a capability to its root for a
/// view to attach. It needs the write right, as files are made there in
/// the directory's name, and no other: what it makes is reached through
/// that capability alone, and covers nothing of anyone else's. Out of
/// line, as `mount_fuse` is.
#[inline(never)]
fn serve_fuse_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = directory::ServeFuseArgs::decode(args)?;
    let dir = directory_of(found, Rights::WRITE)?;
    let to = SlotRef::new(user.cspace, a.to);
    // Checked first: a connection that is served is used up, even if its
    // root's capability then has nowhere to go.
    must_be_empty(to)?;
    let (_, file) = objects::file(user.cspace, a.connection, Rights::READ.union(Rights::WRITE))?;
    let conn = fs::fuse::channel_of(&file.at.node).ok_or(error(Kernel::WrongKind))?.connection();
    let maker = match a.map {
        0 => None,
        slot => {
            let map = super::users::map_in(user, slot, Rights::WRITE)?;
            Some((map.map.owner, map.map.owner_group))
        }
    };
    let made = radix_fuse::FuseFs::serve(conn, maker).map_err(fs::status)?;
    let root = radix_vfs::FileSystem::root(&*made);
    let mount = Mount::apart(made, "fuse").map_err(|_| error(Kernel::NoMemory))?;
    let object = FileObject::new(Location::new(mount, root), dir.name.clone())
        .ok_or(error(Kernel::NoMemory))?;
    // Never control: nothing is mounted on it, and it makes no views. The
    // bypass right as the caller has it, as what is opened beneath has.
    let bypass = found.cap.rights().intersection(Rights::BYPASS);
    let rights = Rights::READ.union(Rights::WRITE).union(Rights::COPY).union(Rights::TRANSFER);
    install_file(user, to, ObjectKind::Directory, rights.union(bypass), object, false)?;
    answer(label, 0, [0; 8])
}

/// `map_owners`: a capability to the directory `found` designates, in the
/// caller's slot `to`, whose name shows owners and modes through the user
/// map in slot `map`, which needs the write right (ADR 0632): with the
/// rights of `found`'s capability but bypass, which a mapped capability
/// never has. What is opened through it keeps the map.
#[inline(never)]
fn map_owners_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = directory::MapOwnersArgs::decode(args)?;
    let dir = directory_of(found, Rights::NONE)?;
    let map = super::users::map_in(user, a.map, Rights::WRITE)?;
    let name = dir.name.clone().with_map(Some(map));
    let object = FileObject::stamped(dir, name).ok_or(error(Kernel::NoMemory))?;
    let to = SlotRef::new(user.cspace, a.to);
    let rights = usable_rights(&found.cap, dir).difference(Rights::BYPASS);
    install_file(user, to, ObjectKind::Directory, rights, object, false)?;
    answer(label, 0, [0; 8])
}

/// `without_sockets`: a capability to the directory `found` designates, in
/// the caller's slot `to`, with its rights, through which no socket is
/// reached by its name (ADR 1482).
#[inline(never)]
fn without_sockets_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = directory::WithoutSocketsArgs::decode(args)?;
    let dir = directory_of(found, Rights::NONE)?;
    let object = FileObject::without_sockets(dir).ok_or(error(Kernel::NoMemory))?;
    let to = SlotRef::new(user.cspace, a.to);
    install_file(user, to, ObjectKind::Directory, usable_rights(&found.cap, dir), object, false)?;
    answer(label, 0, [0; 8])
}

/// `memory_filesystem`: a memory filesystem of its own, on a mount in no
/// tree, with a capability to its root for a view to attach, as
/// `serve_fuse`'s (`fs::shm::apart`), with the write right for the same
/// reason. Out of line, as `serve_fuse` is.
///
/// The capability has the bypass right: the filesystem is new and its
/// maker alone holds it, and a container's runtime reads and makes its
/// System V objects whatever their modes say (`ipc_records`,
/// `ipc_restore`). The right reaches nothing else: a walk from it stays beneath its root, and
/// a view made from it takes only places reached with the bypass right
/// (`radix_vfs::view`), so the maker passes the second gate nowhere it
/// did not before.
#[inline(never)]
fn memory_filesystem_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = directory::MemoryFilesystemArgs::decode(args)?;
    let dir = directory_of(found, Rights::WRITE)?;
    let to = SlotRef::new(user.cspace, a.to);
    must_be_empty(to)?;
    let domain = super::domain::to_charge(user, a.domain)?;
    let (root, mount) = fs::shm::apart(a.size, domain).map_err(fs::status)?;
    let object = FileObject::new(Location::new(mount, root), dir.name.clone())
        .ok_or(error(Kernel::NoMemory))?;
    // Never control: nothing is mounted on it.
    let rights = Rights::READ
        .union(Rights::WRITE)
        .union(Rights::COPY)
        .union(Rights::TRANSFER)
        .union(Rights::BYPASS);
    install_file(user, to, ObjectKind::Directory, rights, object, false)?;
    answer(label, 0, [0; 8])
}

/// `temporary_filesystem`: a tmpfs of its own, on a mount in no tree, with
/// a capability to its root for a view to attach, as `memory_filesystem`
/// gives one, with the write right for the same reason. No bypass right: its
/// maker makes what is in it as its own name.
#[inline(never)]
fn temporary_filesystem_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = directory::TemporaryFilesystemArgs::decode(args)?;
    let dir = directory_of(found, Rights::WRITE)?;
    let to = SlotRef::new(user.cspace, a.to);
    must_be_empty(to)?;
    let domain = super::domain::to_charge(user, a.domain)?;
    let (root, mount) = fs::tmpfs_apart(a.size, domain).map_err(fs::status)?;
    let object = FileObject::new(Location::new(mount, root), dir.name.clone())
        .ok_or(error(Kernel::NoMemory))?;
    // Never control: nothing is mounted on it.
    let rights = Rights::READ.union(Rights::WRITE).union(Rights::COPY).union(Rights::TRANSFER);
    install_file(user, to, ObjectKind::Directory, rights, object, false)?;
    answer(label, 0, [0; 8])
}

/// `pts_instance`: a folder of pseudo-terminals of its own (ADR 0957),
/// on a mount in no tree, with a capability to it for a view to attach at
/// a container's `/dev/pts`, as `memory_filesystem` gives one, with the
/// write right for the same reason.
#[inline(never)]
fn pts_instance_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = directory::PtsInstanceArgs::decode(args)?;
    let dir = directory_of(found, Rights::WRITE)?;
    let to = SlotRef::new(user.cspace, a.to);
    must_be_empty(to)?;
    let (root, mount) = tty::instance().map_err(fs::status)?;
    let object = FileObject::new(Location::new(mount, root), dir.name.clone())
        .ok_or(error(Kernel::NoMemory))?;
    let rights = Rights::READ.union(Rights::WRITE).union(Rights::COPY).union(Rights::TRANSFER);
    install_file(user, to, ObjectKind::Directory, rights, object, false)?;
    answer(label, 0, [0; 8])
}

/// Logs what `mount` mounted, a directory of another mount's if `bind`,
/// having let go of it first, and counts the mount as a change of the
/// devices': whoever keeps up with them keeps up with what is mounted from
/// them too, as volumed(8) does (ADR 0821). A program may find it mounted
/// as soon as it is in the table, and an unmount fails while a handle
/// holds a mount, as this one would while the log waits for other lines:
/// the `volumes` boot test's remount and eject, run as soon as volumed's
/// mount was there, failed with EBUSY. Out of line, so its buffer is not
/// in [`mount_method`]'s frame, which Btrfs's mount makes the deepest.
#[inline(never)]
fn mounted(mount: radix_vfs::mount::MountRef, bind: bool) {
    use core::fmt::Write;
    // As much as the log keeps of a line.
    let mut said = radix_klog::TextBuf::<496>::new();
    let _ = write!(
        said,
        "{}{} from {} on /{}{}",
        if bind { "a directory of " } else { "" },
        mount.fs.kind().name(),
        mount.source(),
        mount.path(),
        if mount.read_only() { ", read-only" } else { "" },
    );
    if !bind {
        let mut name = radix_klog::TextBuf::<32>::new();
        let _ = mount.fs.label(&mut name);
        if !name.as_str().is_empty() {
            let _ = write!(said, ", labelled {}", name.as_str());
        }
        if let Some(owner) = mount.fs.owner() {
            let _ = write!(said, ", for user {owner}");
        }
    }
    drop(mount);
    info!("Files: mounted {said}");
    fs::device_changes::changed();
}

/// The methods that make and add to views (ADR 0215), out of
/// [`directory_method`], so as not to grow the frame every directory
/// method shares.
#[inline(never)]
fn view_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    let cspace = user.cspace;
    match label {
        directory::MAKE_VIEW => {
            let a = directory::MakeViewArgs::decode(args)?;
            // Its id is a Linux program's mount namespace's (ADR 0634).
            let id = super::memberships::next_id();
            make_view(user, found, a.to, id)?;
            answer(label, 0, [0; 8])
        }
        directory::ATTACH => {
            let a = directory::AttachArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (what_rights, what) = attached(cspace, a.what)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let read_only = !what_rights.contains(Rights::WRITE);
            vfs()?
                .attach(
                    &dir.at,
                    path.as_str()?,
                    &what.at,
                    &who(&me, what_rights, &what)?,
                    AttachFlags { read_only, locked: a.locked },
                )
                .map_err(view_status)?;
            answer(label, 0, [0; 8])
        }
        directory::ATTACH_NAMES => {
            let a = directory::AttachNamesArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (what_rights, what) = other_directory(cspace, a.what, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let bytes = view_names(a.names)?;
            let mut names = [""; radix_vfs::named::NAMES_MAX];
            let mut count = 0;
            for name in bytes.split(|&b| b == 0).filter(|name| !name.is_empty()) {
                let slot = names.get_mut(count).ok_or(error(Kernel::InvalidArgument))?;
                *slot = core::str::from_utf8(name)
                    .map_err(|_| fs::status(radix_vfs::Error::BadName))?;
                count += 1;
            }
            // Each name ends with a NUL: a last one without is cut short.
            if bytes.last().is_some_and(|&b| b != 0) {
                return Err(error(Kernel::InvalidArgument));
            }
            let read_only = !what_rights.contains(Rights::WRITE);
            vfs()?
                .attach_names(
                    &dir.at,
                    path.as_str()?,
                    &what.at,
                    &who(&me, what_rights, &what)?,
                    AttachFlags { read_only, locked: a.locked },
                    &names[..count],
                )
                .map_err(view_status)?;
            answer(label, 0, [0; 8])
        }
        directory::ATTACH_UNDER => {
            let a = directory::AttachUnderArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (what_rights, what) = other_directory(cspace, a.what, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let read_only = !what_rights.contains(Rights::WRITE);
            vfs()?
                .attach_under(
                    &dir.at,
                    path.as_str()?,
                    &what.at,
                    &who(&me, what_rights, &what)?,
                    AttachFlags { read_only, locked: a.locked },
                )
                .map_err(view_status)?;
            answer(label, 0, [0; 8])
        }
        directory::ATTACH_LINK => {
            let a = directory::AttachLinkArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (mut path, mut target) = (Path::Empty, Path::Empty);
            let (path, target) = (path.copy(a.path)?, target.copy(a.target)?);
            vfs()?
                .attach_link(&dir.at, path.as_str()?, target.as_target()?)
                .map_err(view_status)?;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// Makes a view of `found`'s name with id `id`, owned by the caller's
/// user map, and puts its root in slot `to` with the rights `make_view`
/// gives (ADR 0215).
fn make_view(user: &UserRef, found: &Found, to: u32, id: u64) -> Result<()> {
    let me = Caller::new();
    let dir = directory_of(found, Rights::NONE)?;
    let who = who(&me, found.cap.rights(), dir)?;
    let at = vfs()?.make_view(&who, id, caller_map(user)).map_err(fs::status)?;
    let object = FileObject::new(at, dir.name.clone()).ok_or(error(Kernel::NoMemory))?;
    let rights = view_rights(&found.cap, dir);
    install_file(user, SlotRef::new(user.cspace, to), ObjectKind::Directory, rights, object, false)
}

/// The id of the user map the caller's process is in: 0 for the machine's,
/// which a process in none is in (ADR 0639).
fn caller_map(user: &UserRef) -> u64 {
    user.process.credentials().inside.as_ref().map_or(0, |inside| inside.map.id)
}

/// The id of the mount namespace the caller's own root shows: its view's,
/// or the machine's if its root is no view's (ADR 0634).
fn caller_mount_namespace(user: &UserRef) -> u64 {
    let root = objects::directory(user.cspace, SLOT_ROOT, Rights::NONE).ok();
    root.and_then(|(_, root)| root.at.mount.view_id())
        .unwrap_or(radix_linux::magic::Namespace::Mnt.machine_id())
}

/// The methods that copy, narrow and make views as Phase 18's namespaces
/// need them (ADR 0639), out of [`directory_method`] and [`view_method`]
/// so as not to grow their frames.
#[inline(never)]
fn view_stack_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    let cspace = user.cspace;
    match label {
        directory::COPY_VIEW => {
            let a = directory::CopyViewArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let owner = dir
                .at
                .mount
                .view_owner()
                .ok_or_else(|| view_status(radix_vfs::Error::NotSupported))?;
            // What a map does not own is copied locked, as Linux locks the
            // mounts of a mount namespace copied into a new user namespace.
            let caller = caller_map(user);
            let id = super::memberships::next_id();
            let at = vfs()?.copy_view(&dir.at, caller != owner, id, caller).map_err(view_status)?;
            let object = FileObject::new(at, dir.name.clone()).ok_or(error(Kernel::NoMemory))?;
            let rights = view_rights(&found.cap, dir);
            let to = SlotRef::new(cspace, a.to);
            install_file(user, to, ObjectKind::Directory, rights, object, false)?;
            answer(label, 0, [0; 8])
        }
        directory::DETACH => {
            let a = directory::DetachArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            vfs()?.detach(&dir.at, path.as_str()?, a.lazy).map_err(view_status)?;
            answer(label, 0, [0; 8])
        }
        directory::ATTACH_OVER => {
            let a = directory::AttachOverArgs::decode(args)?;
            let dir = directory_of(found, Rights::CONTROL)?;
            let (what_rights, what) = attached(cspace, a.what)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let flags = AttachFlags {
                read_only: a.flags.contains(AttachOverFlags::READ_ONLY)
                    || !what_rights.contains(Rights::WRITE),
                locked: a.flags.contains(AttachOverFlags::LOCKED),
            };
            vfs()?
                .attach_over(
                    &dir.at,
                    path.as_str()?,
                    &what.at,
                    &who(&me, what_rights, &what)?,
                    flags,
                )
                .map_err(view_status)?;
            answer(label, 0, [0; 8])
        }
        directory::MAKE_VIEW_AS => {
            let a = directory::MakeViewAsArgs::decode(args)?;
            let id = if a.flags.contains(MakeViewFlags::SHARED_NAMESPACE) {
                caller_mount_namespace(user)
            } else {
                super::memberships::next_id()
            };
            make_view(user, found, a.to, id)?;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The methods of extended attributes (ADR 0256), out of
/// [`directory_method`] and [`file_method`] so as not to grow their
/// frames: a directory's, which take a path beneath it, and a file's,
/// which a directory's capability takes too, for the directory itself,
/// as fgetxattr(2) on a directory has it. The rules of each namespace
/// are the VFS's ([`attributes`]).
#[inline(never)]
fn attribute_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    match label {
        directory::GET_ATTRIBUTE => {
            let a = directory::GetAttributeArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let name = AttributeName::copy(a.name)?;
            let who = who(&me, found.cap.rights(), dir)?;
            let at = resolve(&who, &dir.at, path.as_str()?, a.flags)?;
            let value = attributes::get(&who, &*at.node, name.bytes()).map_err(attribute_status)?;
            let results = directory::GetAttributeResults { len: put_bytes(&value, a.buffer)? };
            answer(label, directory::GetAttributeResults::WORDS, results.encode())
        }
        directory::SET_ATTRIBUTE => {
            let a = directory::SetAttributeArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let name = AttributeName::copy(a.name)?;
            let value = attribute_value(a.value)?;
            let how = setting(a.flags)?;
            let follow = if a.flags.contains(AttributeFlags::NO_FOLLOW) {
                PathFlags::NO_FOLLOW
            } else {
                PathFlags::NONE
            };
            let who = who(&me, found.cap.rights(), dir)?;
            let at = resolve(&who, &dir.at, path.as_str()?, follow)?;
            attributes::set(&who, &at, name.bytes(), &value, how).map_err(attribute_status)?;
            if notify::watched() {
                notices::changed(vfs()?, &who, dir, path.as_str()?, &at, IN_ATTRIB);
            }
            answer(label, 0, [0; 8])
        }
        directory::LIST_ATTRIBUTES => {
            let a = directory::ListAttributesArgs::decode(args)?;
            let dir = directory_of(found, Rights::READ)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let who = who(&me, found.cap.rights(), dir)?;
            let at = resolve(&who, &dir.at, path.as_str()?, a.flags)?;
            let names = attributes::list(&who, &*at.node).map_err(attribute_status)?;
            let results = directory::ListAttributesResults { len: put_bytes(&names, a.buffer)? };
            answer(label, directory::ListAttributesResults::WORDS, results.encode())
        }
        directory::REMOVE_ATTRIBUTE => {
            let a = directory::RemoveAttributeArgs::decode(args)?;
            let dir = directory_of(found, Rights::WRITE)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let name = AttributeName::copy(a.name)?;
            let who = who(&me, found.cap.rights(), dir)?;
            let at = resolve(&who, &dir.at, path.as_str()?, a.flags)?;
            attributes::remove(&who, &at, name.bytes()).map_err(attribute_status)?;
            if notify::watched() {
                notices::changed(vfs()?, &who, dir, path.as_str()?, &at, IN_ATTRIB);
            }
            answer(label, 0, [0; 8])
        }
        file::GET_ATTRIBUTE => {
            let a = file::GetAttributeArgs::decode(args)?;
            let file = itself(found, Rights::NONE)?;
            let name = AttributeName::copy(a.name)?;
            let who = who(&me, found.cap.rights(), file)?;
            let value =
                attributes::get(&who, &*file.at.node, name.bytes()).map_err(attribute_status)?;
            let results = file::GetAttributeResults { len: put_bytes(&value, a.buffer)? };
            answer(label, file::GetAttributeResults::WORDS, results.encode())
        }
        file::SET_ATTRIBUTE => {
            let a = file::SetAttributeArgs::decode(args)?;
            let file = itself(found, needs_to_change(user, found, true))?;
            let name = AttributeName::copy(a.name)?;
            let value = attribute_value(a.value)?;
            if a.flags.contains(AttributeFlags::NO_FOLLOW) {
                return Err(Kernel::InvalidArgument.status(2));
            }
            let how = setting(a.flags)?;
            let who = who(&me, found.cap.rights(), file)?;
            attributes::set(&who, &file.at, name.bytes(), &value, how).map_err(attribute_status)?;
            if notify::watched() {
                notify::of_file(file, IN_ATTRIB);
            }
            fs::writeback::throttle();
            answer(label, 0, [0; 8])
        }
        file::LIST_ATTRIBUTES => {
            let a = file::ListAttributesArgs::decode(args)?;
            let file = itself(found, Rights::NONE)?;
            let who = who(&me, found.cap.rights(), file)?;
            let names = attributes::list(&who, &*file.at.node).map_err(attribute_status)?;
            let results = file::ListAttributesResults { len: put_bytes(&names, a.buffer)? };
            answer(label, file::ListAttributesResults::WORDS, results.encode())
        }
        file::REMOVE_ATTRIBUTE => {
            let a = file::RemoveAttributeArgs::decode(args)?;
            let file = itself(found, needs_to_change(user, found, true))?;
            let name = AttributeName::copy(a.name)?;
            let who = who(&me, found.cap.rights(), file)?;
            attributes::remove(&who, &file.at, name.bytes()).map_err(attribute_status)?;
            if notify::watched() {
                notify::of_file(file, IN_ATTRIB);
            }
            fs::writeback::throttle();
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The right that `found`'s capability needs for `user`'s process to change
/// the owner, mode, times or attributes of what it designates, or of what
/// is beneath it unless `itself`: the write right, or the read right for
/// what the process opened to change so ([`FileObject::is_own`]). The
/// change is checked as any other after that.
fn needs_to_change(user: &UserRef, found: &Found, itself: bool) -> Rights {
    let opened = match &found.object {
        Some(Object::File(object) | Object::Directory(object)) if itself => object,
        _ => return Rights::WRITE,
    };
    if !found.cap.rights().contains(Rights::WRITE)
        && opened.is_own(user.process.number(), user.process.user())
    {
        Rights::READ
    } else {
        Rights::WRITE
    }
}

/// The file or directory `found` designates, for a file method that a
/// directory's capability takes too, if its capability has `needs`.
fn itself(found: &Found, needs: Rights) -> Result<&FileRef> {
    match &found.object {
        Some(Object::Directory(_)) => directory_of(found, needs),
        _ => file_of(found, needs),
    }
}

/// An extended attribute's name, copied in from the caller.
struct AttributeName {
    bytes: [u8; directory::ATTRIBUTE_NAME_MAX as usize],
    len: usize,
}

impl AttributeName {
    /// Copies the name in `buffer` from the caller: out_of_range if it is
    /// longer than ATTRIBUTE_NAME_MAX, as Linux's ERANGE.
    fn copy(buffer: UserBuffer) -> Result<AttributeName> {
        if buffer.len > directory::ATTRIBUTE_NAME_MAX {
            return Err(error(Kernel::OutOfRange));
        }
        let mut name = AttributeName { bytes: [0; _], len: buffer.len as usize };
        if !radix_ipc::range::user_bytes(buffer.address, buffer.len)
            || !Arch::copy_from_user(&mut name.bytes[..name.len], buffer.address)
        {
            return Err(error(Kernel::BadAddress));
        }
        Ok(name)
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// An extended attribute's value, copied in from the caller:
/// arguments_too_long past ATTRIBUTE_VALUE_MAX, as Linux's E2BIG.
/// The names `attach_names` takes, copied in: at most
/// [`radix_vfs::named::NAMES_MAX`] names of [`radix_vfs::NAME_MAX`]
/// bytes, each with its NUL.
fn view_names(buffer: UserBuffer) -> Result<alloc::vec::Vec<u8, radix_mm::Kmalloc>> {
    const MOST: u64 = (radix_vfs::named::NAMES_MAX * (radix_vfs::NAME_MAX + 1)) as u64;
    if buffer.len == 0 || buffer.len > MOST {
        return Err(error(Kernel::InvalidArgument));
    }
    if !radix_ipc::range::user_bytes(buffer.address, buffer.len) {
        return Err(error(Kernel::BadAddress));
    }
    let mut names = radix_mm::bytes::zeroed(buffer.len as usize, HEAP.with(Flags::MAY_SLEEP))
        .map_err(|_| error(Kernel::NoMemory))?;
    if !Arch::copy_from_user(&mut names, buffer.address) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(names)
}

fn attribute_value(buffer: UserBuffer) -> Result<alloc::vec::Vec<u8, radix_mm::Kmalloc>> {
    if buffer.len > directory::ATTRIBUTE_VALUE_MAX {
        return Err(error(Kernel::ArgumentsTooLong));
    }
    if !radix_ipc::range::user_bytes(buffer.address, buffer.len) {
        return Err(error(Kernel::BadAddress));
    }
    let mut value = radix_mm::bytes::zeroed(buffer.len as usize, HEAP.with(Flags::MAY_SLEEP))
        .map_err(|_| error(Kernel::NoMemory))?;
    if !Arch::copy_from_user(&mut value, buffer.address) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(value)
}

/// How `flags` set an attribute: invalid_argument for create and replace
/// together.
fn setting(flags: AttributeFlags) -> Result<Setting> {
    match (flags.contains(AttributeFlags::CREATE), flags.contains(AttributeFlags::REPLACE)) {
        (false, false) => Ok(Setting::Either),
        (true, false) => Ok(Setting::Create),
        (false, true) => Ok(Setting::Replace),
        (true, true) => Err(error(Kernel::InvalidArgument)),
    }
}

/// Copies `bytes` to the caller's `buffer` and gives their length, or
/// gives the length alone for an empty buffer, as getxattr(2) and
/// listxattr(2) do: out_of_range if they do not fit.
fn put_bytes(bytes: &[u8], buffer: UserBuffer) -> Result<u64> {
    if buffer.len == 0 {
        return Ok(bytes.len() as u64);
    }
    if (bytes.len() as u64) > buffer.len {
        return Err(error(Kernel::OutOfRange));
    }
    if !radix_ipc::range::user_bytes(buffer.address, bytes.len() as u64)
        || !Arch::copy_to_user(buffer.address, bytes)
    {
        return Err(error(Kernel::BadAddress));
    }
    Ok(bytes.len() as u64)
}

/// The status of an attribute method's failure: as [`fs::status`], but a
/// node that keeps no attributes is not_supported, Linux's EOPNOTSUPP.
fn attribute_status(err: radix_vfs::Error) -> radix_abi::Status {
    match err {
        radix_vfs::Error::NotSupported => Kernel::NotSupported.status(0),
        err => fs::status(err),
    }
}

/// Puts a capability with `rights` to `object`, a file or directory
/// object of `kind`, in `to`, charged to the caller's process from the
/// stock of `user`, the running thread; with `close_on_exec`, the slot
/// gets that flag in the same step, so that no `fork` copies it without.
pub fn install_file(
    user: &UserThread,
    to: SlotRef,
    kind: ObjectKind,
    rights: Rights,
    object: FileRef,
    close_on_exec: bool,
) -> Result<()> {
    // From the thread's own stock of its process's charges (ADR 0405).
    debug_assert!(super::runs(user), "a stock touched by another thread than its own");
    let bytes = size_of::<FileObject>() as u64;
    let charge = Account::charge_from(user.process.account(), &user.stock, bytes)?;
    let mut object = Some(match kind {
        ObjectKind::Directory => Object::Directory(object),
        _ => Object::File(object),
    });
    // Made before the space's lock is taken, then placed and flagged under
    // one hold of it (ADR 0405), so no exec finds the descriptor without
    // its close_on_exec.
    let flags = if close_on_exec { SlotFlags::CLOSE_ON_EXEC.0 as u8 } else { 0 };
    let record = |_, kept: &mut _| objects::record(kept, &mut object, Some(charge));
    let made = caps::create_in(to, kind, rights, flags, record).map(drop).map_err(cap_error);
    // Not made: it goes now, with the store's locks gone.
    drop(object);
    made
}

/// The Linux table's listing (ADR 0611): the entries of the directory in
/// `user`'s slot `slot` from `cursor`, given to `f` as `list` gives them
/// (the cursor after each, its name and its kind) until it returns false,
/// with the checks `list` makes.
pub(super) fn list_with(
    user: &UserRef,
    slot: u32,
    cursor: u64,
    f: &mut dyn FnMut(u64, &str, Kind) -> bool,
) -> Result<()> {
    let me = Caller::new();
    let (cap, dir) = objects::directory(user.cspace, slot, Rights::READ)?;
    let who = who(&me, cap.rights(), &dir)?;
    vfs()?.list(&who, &dir.at, cursor, list_end(&dir, cursor)?, f).map_err(fs::status)
}

/// Where the listing of `dir` ends that is at `cursor`: one that begins
/// finds out, and goes on to there from its later cursors. So it ends
/// though a program adds names while it reads them, as `sed -i` does for
/// each file that `find` gives it.
fn list_end(dir: &FileObject, cursor: u64) -> Result<u64> {
    let known = dir.list_end.load(Ordering::Relaxed);
    if cursor != 0 && known != 0 {
        return Ok(known);
    }
    let end = vfs()?.list_end(&dir.at).map_err(fs::status)?;
    dir.list_end.store(end, Ordering::Relaxed);
    Ok(end)
}

/// The Linux table's `chdir` and `fchdir` (ADR 0611): where `path` leads
/// beneath the directory in `user`'s slot `slot`, as a path from that
/// directory (`/` and then the names, links and `..` worked out), if it
/// is a directory the caller may search, as Dukovo's C library finds out
/// with `stat`, `check_access` and `real_path` before `set_directory`.
pub(super) fn directory_path(
    user: &UserRef,
    slot: u32,
    path: &[u8],
) -> Result<alloc::vec::Vec<u8, radix_mm::Kmalloc>> {
    let me = Caller::new();
    let (cap, dir) = objects::directory(user.cspace, slot, Rights::READ)?;
    let who = who(&me, cap.rights(), &dir)?;
    let path = radix_vfs::path::parse(path).map_err(fs::status)?;
    let vfs = vfs()?;
    let at = vfs.resolve(&who, &dir.at, path).map_err(fs::status)?;
    if at.node.kind() != Kind::Directory {
        return Err(FileError::NotDirectory.status(0));
    }
    who.check(&*at.node, want::EXECUTE).map_err(fs::status)?;
    let mut out = radix_mm::bytes::zeroed(PATH_MAX + 1, HEAP.with(Flags::MAY_SLEEP))
        .map_err(|_| error(Kernel::NoMemory))?;
    out[0] = b'/';
    let len = vfs
        .real_path(&who, &dir.at, path, &mut radix_vfs::SliceMut(&mut out[1..]))
        .map_err(fs::status)?;
    if len > PATH_MAX {
        return Err(fs::status(radix_vfs::Error::NameTooLong));
    }
    // The directory itself is `.`, which the root's path does without.
    let len = if out[1..=len] == *b"." { 1 } else { len + 1 };
    out.truncate(len);
    Ok(out)
}

/// The most bytes of entries one listing gives; a program with room for
/// more asks for them from where it stopped.
const LIST_MAX: usize = 64 << 10;

/// Writes the directory's entries from `cursor` into the caller's buffer
/// as DirEntry records. A filesystem lists them with locks of its own held,
/// which a fault on the buffer may need, as it may show a file of that
/// filesystem: so they are copied to the program once the listing is made.
fn list(
    who: &Who,
    dir: &FileObject,
    cursor: u64,
    address: u64,
    len: usize,
) -> Result<directory::ListResults> {
    let heap = HEAP.with(Flags::MAY_SLEEP);
    // One page does where memory has no longer run that is free.
    let mut out = radix_mm::bytes::zeroed(len.min(LIST_MAX), heap)
        .or_else(|_| radix_mm::bytes::zeroed(len.min(radix_mm::PAGE_SIZE), heap))
        .map_err(|_| error(Kernel::NoMemory))?;
    let mut used = 0usize;
    let mut count = 0u32;
    let mut next = cursor;
    let mut first_too_big = false;
    vfs()?
        .list(who, &dir.at, cursor, list_end(dir, cursor)?, &mut |after, name, kind| {
            let size = (directory::DirEntry::SIZE + name.len()).next_multiple_of(8);
            let Some(entry) = out.get_mut(used..used + size) else {
                first_too_big = count == 0;
                return false;
            };
            let (header, rest) = entry.split_at_mut(directory::DirEntry::SIZE);
            header[..8].copy_from_slice(&after.to_le_bytes());
            header[directory::DirEntry::OFFSET_KIND] = file_kind(kind).raw();
            header[directory::DirEntry::OFFSET_NAME_LEN..directory::DirEntry::OFFSET_NAME_LEN + 2]
                .copy_from_slice(&(name.len() as u16).to_le_bytes());
            rest[..name.len()].copy_from_slice(name.as_bytes());
            used += size;
            count += 1;
            next = after;
            true
        })
        .map_err(fs::status)?;
    if first_too_big {
        // Not even one entry fits: an empty answer would read as the end.
        return Err(Kernel::InvalidArgument.status(1));
    }
    if !Arch::copy_to_user(address, &out[..used]) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(directory::ListResults { count, used: used as u64, next })
}

/// The file interface, on the file `found` in a slot, for `user`'s
/// thread, kept out of line, as [`super::methods::call`] says.
#[inline(never)]
pub fn file_method(user: &UserRef, found: &Found, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let me = Caller::new();
    match label {
        file::READ => {
            let a = file::ReadArgs::decode(args)?;
            let file = file_of(found, Rights::READ)?;
            let (address, len) = user_range(a.buffer)?;
            let count = read(user, file, a.offset, address, len, false)?;
            let results = file::ReadResults { count };
            answer(label, file::ReadResults::WORDS, results.encode())
        }
        file::WRITE => {
            let a = file::WriteArgs::decode(args)?;
            let file = file_of(found, Rights::WRITE)?;
            let (address, len) = user_range(a.data)?;
            let count = write(user, file, a.offset, address, len, false)?;
            let results = file::WriteResults { count };
            answer(label, file::WriteResults::WORDS, results.encode())
        }
        file::STAT => {
            let a = file::StatArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            // A view's folder shows the directory under it (ADR 0640).
            let below = file.at.under();
            let at = below.as_ref().unwrap_or(&file.at);
            at.node.ask(true).map_err(fs::status)?;
            put_status(&me, file.name.map.as_ref(), &at.mount, &at.node, a.buffer)?;
            answer(label, 0, [0; 8])
        }
        file::SET_TIMES => {
            let a = file::SetTimesArgs::decode(args)?;
            let file = file_of(found, needs_to_change(user, found, true))?;
            set_times(&who(&me, found.cap.rights(), file)?, &file.at, a.accessed, a.modified)?;
            if notify::watched() {
                notify::of_file(file, IN_ATTRIB);
            }
            fs::writeback::throttle();
            answer(label, 0, [0; 8])
        }
        file::SET_ACCESS => {
            let a = file::SetAccessArgs::decode(args)?;
            let file = file_of(found, needs_to_change(user, found, true))?;
            set_access(
                &me,
                &who(&me, found.cap.rights(), file)?,
                &file.at,
                a.owner,
                a.group,
                a.mode,
            )?;
            if notify::watched() {
                notify::of_file(file, IN_ATTRIB);
            }
            fs::writeback::throttle();
            answer(label, 0, [0; 8])
        }
        file::SET_SIZE => {
            let a = file::SetSizeArgs::decode(args)?;
            let file = file_of(found, Rights::WRITE)?;
            file.at.writable().map_err(fs::status)?;
            grows_within_file_size(user, &file.at.node, a.size)?;
            changes_contents(file)?;
            file.at.node.set_size(a.size).map_err(fs::status)?;
            if notify::watched() {
                notify::of_file(file, IN_MODIFY);
            }
            fs::writeback::throttle();
            answer(label, 0, [0; 8])
        }
        file::SYNC => {
            file::SyncArgs::decode(args)?;
            // As POSIX's fsync, whatever the file was opened for.
            let file = file_of(found, Rights::NONE)?;
            sync(file)?;
            answer(label, 0, [0; 8])
        }
        file::FORGET => {
            file::ForgetArgs::decode(args)?;
            let file = file_of(found, Rights::READ)?;
            sync(file)?;
            file.at.node.forget();
            answer(label, 0, [0; 8])
        }
        file::SEEK => {
            let a = file::SeekArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            let offset = seek(file, a.offset, a.whence)?;
            answer(label, file::SeekResults::WORDS, file::SeekResults { offset }.encode())
        }
        file::STATUS_FLAGS => {
            let a = file::StatusFlagsArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            let old = file.description();
            if a.set {
                file.set_description(Description {
                    append: a.flags.contains(DescriptionFlags::APPEND),
                    non_blocking: a.flags.contains(DescriptionFlags::NON_BLOCKING),
                    ..old
                });
            }
            let mut flags = DescriptionFlags::NONE;
            if old.append {
                flags = flags.union(DescriptionFlags::APPEND);
            }
            if old.non_blocking {
                flags = flags.union(DescriptionFlags::NON_BLOCKING);
            }
            answer(
                label,
                file::StatusFlagsResults::WORDS,
                file::StatusFlagsResults { flags }.encode(),
            )
        }
        file::CONTROL => {
            let a = file::ControlArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            file.touch();
            let result = match target(file) {
                Target::Tty(handle) => {
                    handle.control(user, a.request, a.argument, a.buffer, a.size)?
                }
                Target::Pipe(_)
                | Target::Socket(_)
                | Target::Inet(_)
                | Target::Node
                | Target::Watch
                    if a.request == terminal::READABLE && has_unread_count(file) =>
                {
                    let len = match target(file) {
                        Target::Pipe(end) => end.pipe().len(),
                        Target::Socket(socket) => socket.pending(),
                        Target::Inet(socket) => socket.pending(),
                        Target::Node => unread_in_file(file),
                        Target::Watch => {
                            file.watch_file().map_or(0, crate::fs::watch_file::WatchFile::pending)
                        }
                        _ => 0,
                    } as u32;
                    if a.size < 4 || !Arch::copy_to_user(a.buffer, &len.to_le_bytes()) {
                        return Err(error(Kernel::BadAddress));
                    }
                    0
                }
                Target::Kmsg if a.request == radix_abi::kernel_log::CLEAR => {
                    // Anyone may write to the log; only its reader may
                    // clear it (ADR 0252).
                    found
                        .cap
                        .check(ObjectKind::File, Rights::READ.union(Rights::WRITE))
                        .map_err(cap_error)?;
                    fs::kmsg::clear();
                    0
                }
                Target::Input => input_control(user, found, file, &a)?,
                Target::Capture => {
                    let size = a.size;
                    let copy_in = |bytes: &mut [u8]| {
                        if size < bytes.len() as u64 || !Arch::copy_from_user(bytes, a.buffer) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    let copy_out = |bytes: &[u8]| {
                        if size < bytes.len() as u64 || !Arch::copy_to_user(a.buffer, bytes) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    fs::capture::control(file, a.request, a.size, copy_in, copy_out)?;
                    0
                }
                Target::Audio => {
                    let may_write = found.cap.check(ObjectKind::File, Rights::WRITE).is_ok();
                    let size = a.size;
                    let mut copy_in = |bytes: &mut [u8]| {
                        if size < bytes.len() as u64 || !Arch::copy_from_user(bytes, a.buffer) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    let mut copy_out = |bytes: &[u8]| {
                        if size < bytes.len() as u64 || !Arch::copy_to_user(a.buffer, bytes) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    crate::audio::control(file, a.request, may_write, &mut copy_in, &mut copy_out)?;
                    0
                }
                Target::Display => display_control(user, found, file, &a)?,
                Target::Ipmi => {
                    // The BMC can restart the machine: a description
                    // opened to read only may not send to it.
                    found.cap.check(ObjectKind::File, Rights::WRITE).map_err(cap_error)?;
                    let size = a.size;
                    let copy_in = |bytes: &mut [u8]| {
                        if size < bytes.len() as u64 || !Arch::copy_from_user(bytes, a.buffer) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    let copy_out = |bytes: &[u8]| {
                        if size < bytes.len() as u64 || !Arch::copy_to_user(a.buffer, bytes) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    fs::ipmi::control(file, a.request, a.size, copy_in, copy_out)?;
                    0
                }
                Target::UsbPackets(opened) => {
                    // As the BMC's: a description opened to read only may
                    // not ask anything of the device.
                    found.cap.check(ObjectKind::File, Rights::WRITE).map_err(cap_error)?;
                    let copy_in = |bytes: &mut [u8]| {
                        if !Arch::copy_from_user(bytes, a.buffer) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    let copy_out = |bytes: &[u8]| {
                        if !Arch::copy_to_user(a.buffer, bytes) {
                            return Err(error(Kernel::BadAddress));
                        }
                        Ok(())
                    };
                    let request = (a.request, a.argument);
                    fs::usb_packets::control(opened, request, a.size, copy_in, copy_out)?
                }
                Target::Node if crate::backlight::is_device_file(&file.at.node) => {
                    found.cap.check(ObjectKind::File, Rights::WRITE).map_err(cap_error)?;
                    crate::backlight::control(a.request, a.argument)?;
                    0
                }
                Target::Node if matches!(a.request, file::CLONE | file::CLONE_RANGE) => {
                    clone_file(user, found, file, &a)?;
                    0
                }
                Target::Node => {
                    let Some(device) = file.at.node.block_device() else {
                        return Err(error(Kernel::NotTerminal));
                    };
                    let may_write = found.cap.check(ObjectKind::File, Rights::WRITE).is_ok();
                    let may_read = found.cap.check(ObjectKind::File, Rights::READ).is_ok();
                    fs::disk::control(&device, a.request, a.argument, (may_read, may_write))?;
                    0
                }
                _ => return Err(error(Kernel::NotTerminal)),
            };
            answer(label, file::ControlResults::WORDS, file::ControlResults { result }.encode())
        }
        file::LOCK | file::LOCK_HOLDER => lock_method(user, found, ObjectKind::File, label, args),
        file::SEND => {
            let a = file::SendArgs::decode(args)?;
            let (address, len) = user_range(a.data)?;
            let count = send_of(user, found, &UserIn { address, len }, a.flags)?;
            answer(label, file::SendResults::WORDS, file::SendResults { count }.encode())
        }
        file::RECEIVE => {
            let a = file::ReceiveArgs::decode(args)?;
            let (address, len) = user_range(a.buffer)?;
            let count = receive_of(user, found, &mut UserOut { address, len }, a.flags)?;
            answer(label, file::ReceiveResults::WORDS, file::ReceiveResults { count }.encode())
        }
        file::SHUTDOWN => {
            let a = file::ShutdownArgs::decode(args)?;
            match any_socket_of(found, Rights::NONE)?.1 {
                AnySocket::Unix(socket) => socket.shutdown(a.read, a.write)?,
                AnySocket::Inet(socket) => socket.shutdown(a.read, a.write)?,
            }
            answer(label, 0, [0; 8])
        }
        file::LISTEN => {
            let a = file::ListenArgs::decode(args)?;
            match any_socket_of(found, Rights::WRITE)?.1 {
                AnySocket::Unix(socket) => {
                    socket::listen(socket, a.backlog, socket::Peer::of(&user.process))?;
                }
                AnySocket::Inet(socket) => socket.listen(a.backlog)?,
            }
            answer(label, 0, [0; 8])
        }
        file::ACCEPT => {
            let a = file::AcceptArgs::decode(args)?;
            let (file, socket) = any_socket_of(found, Rights::READ)?;
            // The slot first, so that no connection is taken for nothing.
            must_be_empty(SlotRef::new(user.cspace, a.to))?;
            let non_blocking = file.description().non_blocking;
            match socket {
                AnySocket::Unix(socket) => {
                    socket::accept(user, socket, a.to, a.flags, non_blocking)?;
                }
                AnySocket::Inet(socket) => {
                    inet::accept(user, socket, a.to, a.flags, non_blocking)?;
                }
            }
            answer(label, 0, [0; 8])
        }
        file::SOCKET_NAME => {
            let a = file::SocketNameArgs::decode(args)?;
            let (address, len) = user_range(a.buffer)?;
            let name = socket_name_of(found, a.peer)?;
            let bytes = name.bytes();
            let fits = &bytes[..bytes.len().min(len)];
            if !fits.is_empty() && !Arch::copy_to_user(address, fits) {
                return Err(error(Kernel::BadAddress));
            }
            let results = file::SocketNameResults { len: bytes.len() as u64 };
            answer(label, file::SocketNameResults::WORDS, results.encode())
        }
        file::SOCKET_STATE => {
            file::SocketStateArgs::decode(args)?;
            let results = match any_socket_of(found, Rights::NONE)?.1 {
                AnySocket::Unix(socket) => {
                    let peer = socket.peer();
                    file::SocketStateResults {
                        listening: socket.listens(),
                        connected: socket.is_connected(),
                        peer: peer.process,
                        user: peer.user,
                        group: peer.group,
                    }
                }
                AnySocket::Inet(socket) => {
                    let (listening, connected) = socket.listens_and_connected();
                    file::SocketStateResults { listening, connected, peer: 0, user: 0, group: 0 }
                }
            };
            answer(label, file::SocketStateResults::WORDS, results.encode())
        }
        file::SOCKET_PEER => {
            file::SocketPeerArgs::decode(args)?;
            let results = match any_socket_of(found, Rights::NONE)?.1 {
                AnySocket::Unix(socket) if !socket.is_connected() => {
                    return Err(error(Kernel::NotConnected));
                }
                AnySocket::Unix(socket) => {
                    let peer = socket.peer();
                    file::SocketPeerResults {
                        process: peer.process,
                        user: peer.user,
                        group: peer.group,
                        login: peer.login.number,
                        login_kind: u32::from(peer.login.kind.raw()),
                    }
                }
                AnySocket::Inet(_) => file::SocketPeerResults {
                    process: 0,
                    user: 0,
                    group: 0,
                    login: 0,
                    login_kind: 0,
                },
            };
            answer(label, file::SocketPeerResults::WORDS, results.encode())
        }
        file::KEEP_LINEAGE => {
            file::KeepLineageArgs::decode(args)?;
            match any_socket_of(found, Rights::WRITE)?.1 {
                AnySocket::Unix(socket) => socket.keep_lineage(user.process.account())?,
                AnySocket::Inet(_) => return Err(error(Kernel::NotSupported)),
            }
            answer(label, 0, [0; 8])
        }
        file::SOCKET_LINEAGE => {
            let a = file::SocketLineageArgs::decode(args)?;
            let (address, len) = user_range(a.entries)?;
            let lineage = match any_socket_of(found, Rights::NONE)?.1 {
                AnySocket::Unix(socket) => socket.lineage()?,
                AnySocket::Inet(_) => return Err(error(Kernel::InvalidArgument)),
            };
            let room = len / LineageEntry::SIZE;
            let mut written = 0;
            for record in lineage.records(a.first as usize).take(room) {
                let to = address + (written * LineageEntry::SIZE) as u64;
                if !Arch::copy_to_user(to, &record) {
                    return Err(error(Kernel::BadAddress));
                }
                written += 1;
            }
            let results = file::SocketLineageResults {
                // At most LINEAGE_MAX.
                count: lineage.len() as u32,
                written: written as u32,
                cut: lineage.is_cut(),
            };
            answer(label, file::SocketLineageResults::WORDS, results.encode())
        }
        file::BIND_ADDRESS => {
            let a = file::BindAddressArgs::decode(args)?;
            bind_address_of(user, found, a.network, || address_in(a.address))?;
            answer(label, 0, [0; 8])
        }
        file::CONNECT_ADDRESS => {
            let a = file::ConnectAddressArgs::decode(args)?;
            connect_address_of(user, found, a.network, || address_in(a.address))?;
            answer(label, 0, [0; 8])
        }
        file::SEND_TO => {
            let a = file::SendToArgs::decode(args)?;
            let (address, len) = user_range(a.data)?;
            let data = UserIn { address, len };
            let to = || address_in(a.address);
            let count = send_to_of(user, found, a.network, to, &data, a.flags)?;
            answer(label, file::SendToResults::WORDS, file::SendToResults { count }.encode())
        }
        file::RECEIVE_FROM => {
            let a = file::ReceiveFromArgs::decode(args)?;
            let (address, len) = user_range(a.buffer)?;
            user_range(a.address)?;
            let mut out = UserOut { address, len };
            let (count, from) = receive_from_of(user, found, &mut out, a.flags)?;
            put_address(from, a.address)?;
            answer(
                label,
                file::ReceiveFromResults::WORDS,
                file::ReceiveFromResults { count }.encode(),
            )
        }
        file::RECEIVE_MESSAGE => {
            let a = file::ReceiveMessageArgs::decode(args)?;
            let (file, socket) = inet_of(found, Rights::READ)?;
            let (address, len) = user_range(a.buffer)?;
            user_range(a.address)?;
            user_range(a.destination)?;
            let mut out = UserOut { address, len };
            let non_blocking =
                a.flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
            let peek = a.flags.contains(SocketFlags::PEEK);
            let received = socket.receive(&mut out, non_blocking, peek)?;
            let v6 = socket.is_ipv6();
            let from = received.from.map_or((None, 0), |(ip, port)| (Some(ip), port));
            put_address(inet::address_of(from, v6, received.scope), a.address)?;
            let port = socket.local_port();
            put_address(inet::address_of((received.to, port), v6, received.scope), a.destination)?;
            user.process.note_read(received.count as u64);
            let count = received_count(&received, a.flags);
            let interface = if socket.kind() == inet::Kind::Stream { 0 } else { received.scope };
            let results =
                file::ReceiveMessageResults { count, interface, info: socket.packet_info() };
            answer(label, file::ReceiveMessageResults::WORDS, results.encode())
        }
        file::RECEIVE_ERROR => {
            let a = file::ReceiveErrorArgs::decode(args)?;
            let (_, socket) = inet_of(found, Rights::READ)?;
            let (address, len) = user_range(a.buffer)?;
            let (report, report_len) = user_range(a.report)?;
            let (heard, v6) = socket.receive_error()?;
            let data = heard.report.data();
            let fits = &data[..data.len().min(len)];
            if !fits.is_empty() && !Arch::copy_to_user(address, fits) {
                return Err(error(Kernel::BadAddress));
            }
            let bytes = inet::error_report(&heard, v6);
            let room = &bytes[..bytes.len().min(report_len)];
            if !room.is_empty() && !Arch::copy_to_user(report, room) {
                return Err(error(Kernel::BadAddress));
            }
            let results =
                file::ReceiveErrorResults { count: fits.len() as u64, kept: data.len() as u64 };
            answer(label, file::ReceiveErrorResults::WORDS, results.encode())
        }
        file::SOCKET_GROUP => {
            let a = file::SocketGroupArgs::decode(args)?;
            let (_, socket) = inet_of(found, Rights::NONE)?;
            // Joining hears the networks this machine is on (ADR 0337).
            if a.join {
                network(user, a.network, Rights::LOCAL)?;
            }
            socket.group(a.join, address_in(a.group)?, a.interface)?;
            answer(label, 0, [0; 8])
        }
        file::SOCKET_OPTION => {
            let a = file::SocketOptionArgs::decode(args)?;
            let needs = if a.set { Rights::WRITE } else { Rights::NONE };
            let set = a.set.then_some(a.value);
            let value = match any_socket_of(found, needs)?.1 {
                AnySocket::Unix(socket) => socket.option(a.option, set)?,
                AnySocket::Inet(socket) => socket.option(a.option, set)?,
            };
            let results = file::SocketOptionResults { value };
            answer(label, file::SocketOptionResults::WORDS, results.encode())
        }
        file::SEND_FILES => {
            let a = file::SendFilesArgs::decode(args)?;
            let (address, len) = user_range(a.data)?;
            let files = || files_to_send(user, a.slots);
            let count = send_files_of(user, found, &UserIn { address, len }, files, a.flags)?;
            answer(label, file::SendFilesResults::WORDS, file::SendFilesResults { count }.encode())
        }
        file::RECEIVE_FILES => {
            let a = file::ReceiveFilesArgs::decode(args)?;
            let (file, socket) = socket_of(found, Rights::READ)?;
            let (received, files, lost) =
                receive_unix(user, file, socket, a.buffer, a.slots, a.flags)?;
            let count = unix_count(&received, a.flags);
            let results = file::ReceiveFilesResults { count, files, lost };
            answer(label, file::ReceiveFilesResults::WORDS, results.encode())
        }
        file::RECEIVE_UNIX => {
            let a = file::ReceiveUnixArgs::decode(args)?;
            let (file, socket) = socket_of(found, Rights::READ)?;
            let (name, name_room) = user_range(a.name)?;
            let (received, files, lost) =
                receive_unix(user, file, socket, a.buffer, a.slots, a.flags)?;
            let from = received.from.bytes();
            let fits = &from[..from.len().min(name_room)];
            if !fits.is_empty() && !Arch::copy_to_user(name, fits) {
                return Err(error(Kernel::BadAddress));
            }
            let results = file::ReceiveUnixResults {
                count: unix_count(&received, a.flags),
                name_len: from.len() as u64,
                files,
                lost,
                process: received.sender.process,
                user: received.sender.user,
                group: received.sender.group,
                credentials: socket.passes_credentials(),
            };
            answer(label, file::ReceiveUnixResults::WORDS, results.encode())
        }
        file::DISCONNECT => {
            file::DisconnectArgs::decode(args)?;
            let (_, socket) = socket_of(found, Rights::NONE)?;
            socket.disconnect()?;
            answer(label, 0, [0; 8])
        }
        file::PIPE_SIZE => {
            let a = file::PipeSizeArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            let Target::Pipe(end) = target(file) else {
                return Err(error(Kernel::WrongKind));
            };
            let size = if a.set { end.pipe().resize(a.size)? } else { end.pipe().size() };
            let results = file::PipeSizeResults { size: size as u64 };
            answer(label, file::PipeSizeResults::WORDS, results.encode())
        }
        file::OWNER => {
            let a = file::OwnerArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            let new = a.set.then_some(fs::Owner { kind: a.kind, id: a.id });
            let owner = description_owner(user, file, new)?;
            let results = file::OwnerResults { kind: owner.kind, id: owner.id };
            answer(label, file::OwnerResults::WORDS, results.encode())
        }
        // A memory file's seals (ADR 0614): adding needs the write right.
        file::SEAL => {
            let a = file::SealArgs::decode(args)?;
            let needs = if a.add == file::Seals::NONE { Rights::NONE } else { Rights::WRITE };
            let file = file_of(found, needs)?;
            let seals = crate::fs::shm::seal(&file.at.node, a.add)?;
            answer(label, file::SealResults::WORDS, file::SealResults { seals }.encode())
        }
        file::WATCH_ADD => {
            let a = file::WatchAddArgs::decode(args)?;
            let mut path = Path::Empty;
            let path = path.copy(a.path)?;
            let watch = watch_add_of(user, found, a.directory, path, a.events)?;
            answer(label, file::WatchAddResults::WORDS, file::WatchAddResults { watch }.encode())
        }
        file::WATCH_REMOVE => {
            let a = file::WatchRemoveArgs::decode(args)?;
            fs::watch_file::remove(file_of(found, Rights::NONE)?, a.watch)?;
            answer(label, 0, [0; 8])
        }
        file::FILESYSTEM_INFO => {
            file::FilesystemInfoArgs::decode(args)?;
            let file = file_of(found, Rights::NONE)?;
            let info = filesystem_info(&file.at);
            let results = file::FilesystemInfoResults {
                filesystem: info.filesystem,
                flags: info.flags,
                block_size: info.block_size,
                blocks: info.blocks,
                free: info.free,
                files: info.files,
                free_files: info.free_files,
            };
            answer(label, file::FilesystemInfoResults::WORDS, results.encode())
        }
        file::GET_ATTRIBUTE
        | file::SET_ATTRIBUTE
        | file::LIST_ATTRIBUTES
        | file::REMOVE_ATTRIBUTE => attribute_method(user, found, label, args),
        file::TIMER_SET | file::TIMER_GET | file::SET_SIGNAL_MASK | file::PROCESS_OF => {
            kernel_file_method(user, found, label, args)
        }
        file::RESTORE => {
            let file = file_of(found, Rights::NONE)?;
            super::checkpoint::restore_file(user, &found.cap, file, label, args)
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// `watch_add`: adds to the watch file `found` designates a watch of the
/// node `path` leads to beneath the caller's directory in slot `directory`,
/// for the Linux `events` of the mask, and returns its number. The node is
/// found as `open` finds it, but for a symbolic link that is the last name,
/// which is followed unless the mask says IN_DONT_FOLLOW (a watch of the link
/// itself), and it must be readable by the caller (denied).
fn watch_add_of(
    user: &UserRef,
    found: &Found,
    directory: u32,
    path: &Path,
    events: u32,
) -> Result<u32> {
    let me = Caller::new();
    use radix_linux::notify::{IN_DONT_FOLLOW, IN_ONLYDIR};
    let file = file_of(found, Rights::NONE)?;
    if file.watch_file().is_none() || radix_linux::notify::check_mask(events).is_err() {
        return Err(error(Kernel::InvalidArgument));
    }
    let (cap, dir) = objects::directory(user.cspace, directory, Rights::READ)?;
    let who = who(&me, cap.rights(), &dir)?;
    let (vfs, path) = (vfs()?, path.as_str()?);
    let at = if events & IN_DONT_FOLLOW != 0 {
        vfs.resolve_link(&who, &dir.at, path)
    } else {
        vfs.resolve(&who, &dir.at, path)
    }
    .map_err(fs::status)?;
    if events & IN_ONLYDIR != 0 && at.node.kind() != Kind::Directory {
        return Err(fs::status(radix_vfs::Error::NotDirectory));
    }
    who.check(&*at.node, want::READ).map_err(fs::status)?;
    // The path the watch was added by, as an open would note it, for a
    // checkpoint (ADR 0957).
    let named = if path.starts_with('/') {
        fs::Opened::from_root(path.as_bytes())
    } else {
        dir.opened.beneath(path.as_bytes())
    };
    fs::watch_file::add(user, file, (&at.node, &named), events)
}

/// [`watch_add_of`] for the Linux table (ADR 0610): the path in the
/// kernel's memory.
pub(super) fn watch_add_given(
    user: &UserRef,
    found: &Found,
    directory: u32,
    path: &[u8],
    events: u32,
) -> Result<u32> {
    let mut taken = Path::Empty;
    let given = [path];
    let path = taken.take(UserBuffer { address: 0, len: 0 }, Paths::Given(&given))?;
    watch_add_of(user, found, directory, path, events)
}

/// radix-file(2)'s `timer_set`, `timer_get`, `set_signal_mask` and
/// `process_of` (ADR 0613): what the kernel's own files take beyond reads
/// and writes. Out of line, so that `file_method`'s frame stays small. A
/// file of another kind fails with invalid_argument, as the methods say.
#[inline(never)]
fn kernel_file_method(
    user: &UserRef,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let file = file_of(found, Rights::NONE)?;
    let wrong = || error(Kernel::InvalidArgument);
    match label {
        file::TIMER_SET => {
            let a = file::TimerSetArgs::decode(args)?;
            file.timer_file().ok_or_else(wrong)?;
            file.touch();
            let offsets = user.process.clock_offsets();
            let (value_ns, interval_ns) =
                fs::timer_file::set(&file.at.node, a.flags, a.value_ns, a.interval_ns, offsets)?;
            let results = file::TimerSetResults { value_ns, interval_ns };
            answer(label, file::TimerSetResults::WORDS, results.encode())
        }
        file::TIMER_GET => {
            file::TimerGetArgs::decode(args)?;
            let timer = file.timer_file().ok_or_else(wrong)?;
            file.touch();
            let (value_ns, interval_ns) = timer.get();
            let results = file::TimerGetResults { value_ns, interval_ns };
            answer(label, file::TimerGetResults::WORDS, results.encode())
        }
        file::SET_SIGNAL_MASK => {
            let a = file::SetSignalMaskArgs::decode(args)?;
            file.signal_file().ok_or_else(wrong)?;
            fs::signal_file::set_mask(&file.at.node, user, a.mask)?;
            answer(label, 0, [0; 8])
        }
        _ => {
            file::ProcessOfArgs::decode(args)?;
            let (pid, exited) = file.process_file().ok_or_else(wrong)?.of();
            let results = file::ProcessOfResults { pid, exited };
            answer(label, file::ProcessOfResults::WORDS, results.encode())
        }
    }
}

/// The file `found` designates and the socket it is of, if its
/// capability has the rights `needs`; not_supported for a network socket,
/// which has none of the methods that take this, and not_socket for any
/// other file.
fn socket_of(found: &Found, needs: Rights) -> Result<(&FileRef, &socket::Socket)> {
    let file = file_of(found, Rights::NONE)?;
    if file.inet().is_some() {
        return Err(error(Kernel::NotSupported));
    }
    let socket = file.socket().ok_or(error(Kernel::NotSocket))?;
    file_of(found, needs)?;
    Ok((file, socket))
}

/// A socket of either family.
enum AnySocket<'a> {
    Unix(&'a socket::Socket),
    Inet(&'a inet::InetSocket),
}

/// The file `found` designates and the socket, of either family, it is
/// of, as [`socket_of`].
fn any_socket_of(found: &Found, needs: Rights) -> Result<(&FileRef, AnySocket<'_>)> {
    let file = file_of(found, Rights::NONE)?;
    let socket = match (file.socket(), file.inet()) {
        (Some(socket), _) => AnySocket::Unix(socket),
        (None, Some(socket)) => AnySocket::Inet(socket),
        (None, None) => return Err(error(Kernel::NotSocket)),
    };
    file_of(found, needs)?;
    Ok((file, socket))
}

/// The file `found` designates and the network socket it is of, as
/// [`socket_of`]: not_supported for a socket of the Unix family.
fn inet_of(found: &Found, needs: Rights) -> Result<(&FileRef, &inet::InetSocket)> {
    match any_socket_of(found, needs)? {
        (file, AnySocket::Inet(socket)) => Ok((file, socket)),
        (_, AnySocket::Unix(_)) => Err(error(Kernel::NotSupported)),
    }
}

/// The name of a socket, as radix-file(2)'s `socket_name` gives it: a
/// Unix socket's, as it was bound, or a network socket's Address.
pub(super) enum SocketName {
    Unix(socket::Name),
    Inet([u8; radix_abi::network::Address::SIZE]),
}

impl SocketName {
    /// Its bytes.
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            SocketName::Unix(name) => name.bytes(),
            SocketName::Inet(address) => address,
        }
    }
}

// The socket methods' work, with the caller's records in the kernel's
// memory: the native methods read and write the caller's around them, and
// the Linux table (ADR 0610), whose records are Linux's, calls them with
// its own. Each checks what its method checks, in the same order.

/// `socket_name`: the name of the socket `found` designates, or with
/// `peer` of the socket at the other end of its connection.
pub(super) fn socket_name_of(found: &Found, peer: bool) -> Result<SocketName> {
    match any_socket_of(found, Rights::NONE)?.1 {
        AnySocket::Unix(socket) => Ok(SocketName::Unix(socket.name(peer)?)),
        AnySocket::Inet(socket) => Ok(SocketName::Inet(socket.name(peer)?)),
    }
}

/// `socket_state`'s process at the other end of the Unix socket `found`
/// designates ([`socket::Socket::peer`]), with the ids a Linux program
/// reads for it, which the method does not give.
pub(super) fn unix_peer_of(found: &Found) -> Result<socket::Peer> {
    Ok(socket_of(found, Rights::NONE)?.1.peer())
}

/// `bind_address`: binds the network socket `found` designates to the
/// address `address` gives, through the network capability in the
/// caller's slot `network_slot`.
pub(super) fn bind_address_of(
    user: &UserRef,
    found: &Found,
    network_slot: u32,
    address: impl FnOnce() -> Result<inet::Given>,
) -> Result<()> {
    let (_, socket) = inet_of(found, Rights::WRITE)?;
    let (authority, space) = network(user, network_slot, Rights::NONE)?;
    same_space(socket, space.as_ref())?;
    if !authority.rights.contains(Rights::SEND)
        && !authority.rights.contains(Rights::LOCAL)
        && !authority.rights.contains(Rights::RECEIVE)
    {
        return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
    }
    let owner =
        Owner { program: user.process.posix.lock().program, process: user.process.number() };
    socket.bind(address()?, &authority, owner)
}

/// `connect_address`: connects the network socket `found` designates to
/// the address `to` gives, through the network capability in the caller's
/// slot `network_slot`.
pub(super) fn connect_address_of(
    user: &UserRef,
    found: &Found,
    network_slot: u32,
    to: impl FnOnce() -> Result<inet::Given>,
) -> Result<()> {
    let (file, socket) = inet_of(found, Rights::WRITE)?;
    let to = to()?;
    network_to(user, network_slot, socket, &to)?;
    socket.connect(to, file.description().non_blocking)
}

/// `send`: sends `data` on the socket `found` designates, of either
/// family. The bytes it sent.
pub(super) fn send_of(
    user: &UserRef,
    found: &Found,
    data: &dyn radix_vfs::In,
    flags: SocketFlags,
) -> Result<u64> {
    let (file, socket) = any_socket_of(found, Rights::WRITE)?;
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let signal = !flags.contains(SocketFlags::NO_SIGNAL);
    let count = match socket {
        AnySocket::Unix(socket) => {
            let sender = socket::Peer::of(&user.process);
            socket.send(data, None, sender, non_blocking, signal)?
        }
        AnySocket::Inet(socket) => socket.send(data, None, non_blocking, signal)?,
    } as u64;
    user.process.note_written(count);
    Ok(count)
}

/// `receive`: receives into `out` on the socket `found` designates, of
/// either family. The bytes it received, or with whole_size a datagram's
/// whole size.
pub(super) fn receive_of(
    user: &UserRef,
    found: &Found,
    out: &mut dyn radix_vfs::Out,
    flags: SocketFlags,
) -> Result<u64> {
    let (file, socket) = any_socket_of(found, Rights::READ)?;
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let peek = flags.contains(SocketFlags::PEEK);
    match socket {
        AnySocket::Unix(socket) => {
            let mut received = socket.receive(out, non_blocking, peek)?;
            received.close_files();
            user.process.note_read(received.count as u64);
            Ok(unix_count(&received, flags))
        }
        AnySocket::Inet(socket) => {
            let count = socket.receive(out, non_blocking, peek)?.count as u64;
            user.process.note_read(count);
            Ok(count)
        }
    }
}

/// `send_to`: sends `data` from the network socket `found` designates to
/// the address `to` gives, through the network capability in the caller's
/// slot `network_slot`; a stream socket sends to where it is connected,
/// as on Linux, and `to` is not asked. The bytes it sent.
pub(super) fn send_to_of(
    user: &UserRef,
    found: &Found,
    network_slot: u32,
    to: impl FnOnce() -> Result<inet::Given>,
    data: &dyn radix_vfs::In,
    flags: SocketFlags,
) -> Result<u64> {
    let (file, socket) = inet_of(found, Rights::WRITE)?;
    let to = match socket.kind() {
        inet::Kind::Stream => None,
        inet::Kind::Datagram | inet::Kind::Ping => {
            let to = to()?;
            network_to(user, network_slot, socket, &to)?;
            Some(to)
        }
    };
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let signal = !flags.contains(SocketFlags::NO_SIGNAL);
    let count = socket.send(data, to, non_blocking, signal)? as u64;
    user.process.note_written(count);
    Ok(count)
}

/// `receive_from`: receives into `out` on the network socket `found`
/// designates. The count `received_count` gives, and the sender's
/// Address.
pub(super) fn receive_from_of(
    user: &UserRef,
    found: &Found,
    out: &mut dyn radix_vfs::Out,
    flags: SocketFlags,
) -> Result<(u64, [u8; radix_abi::network::Address::SIZE])> {
    let (file, socket) = inet_of(found, Rights::READ)?;
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let peek = flags.contains(SocketFlags::PEEK);
    let received = socket.receive(out, non_blocking, peek)?;
    let from = received.from.map_or((None, 0), |(ip, port)| (Some(ip), port));
    let address = inet::address_of(from, socket.is_ipv6(), received.scope);
    user.process.note_read(received.count as u64);
    Ok((received_count(&received, flags), address))
}

/// `send_files`: sends `data` on the Unix socket `found` designates, with
/// the files `files` gives riding on its first byte. The bytes it sent.
pub(super) fn send_files_of(
    user: &UserRef,
    found: &Found,
    data: &dyn radix_vfs::In,
    files: impl FnOnce() -> Result<Option<pipe::Files>>,
    flags: SocketFlags,
) -> Result<u64> {
    let (file, socket) = socket_of(found, Rights::WRITE)?;
    // A datagram or a record may be empty; a stream's files ride on a
    // byte.
    if data.is_empty() && !socket.is_datagram() && !socket.keeps_records() {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let files = files()?;
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let signal = !flags.contains(SocketFlags::NO_SIGNAL);
    let sender = socket::Peer::of(&user.process);
    let count = socket.send(data, files, sender, non_blocking, signal)? as u64;
    user.process.note_written(count);
    Ok(count)
}

/// What [`receive_unix_of`] received.
pub(super) struct UnixReceived {
    /// The bytes, or with whole_size a datagram's whole size.
    pub(super) count: u64,
    /// The sender's name.
    pub(super) from: socket::Name,
    /// The slots of the files that came, in order.
    pub(super) slots: alloc::vec::Vec<u32, radix_mm::Kmalloc>,
    /// How many files were closed for want of room or of a free slot.
    pub(super) lost: u32,
    /// The sender's process, user and group.
    pub(super) sender: socket::Peer,
    /// Whether the socket asks for its senders' credentials.
    pub(super) credentials: bool,
}

/// `receive_unix`: receives into `out` on the Unix socket `found`
/// designates, with room for `room` files, which go in the caller's free
/// slots.
pub(super) fn receive_unix_of(
    user: &UserRef,
    found: &Found,
    out: &mut dyn radix_vfs::Out,
    room: usize,
    flags: SocketFlags,
) -> Result<UnixReceived> {
    let (file, socket) = socket_of(found, Rights::READ)?;
    let mut slots = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    slots.try_reserve_exact(room).map_err(|_| error(Kernel::NoMemory))?;
    let mut put = |_, slot| {
        // Room was reserved for every file there is room for.
        let _ = slots.push_within_capacity(slot);
        Ok(())
    };
    let (received, _, lost) =
        receive_unix_into(user, file, socket, out, (room as u64, &mut put), flags)?;
    Ok(UnixReceived {
        count: unix_count(&received, flags),
        from: received.from,
        slots,
        lost,
        sender: received.sender,
        credentials: socket.passes_credentials(),
    })
}

/// `owner`: the owner of `file`'s description as it was, after making
/// `new` its owner if that is given. A new owner must be there; an old
/// one that has ended reads as none, with the kind it had.
fn description_owner(
    user: &UserRef,
    file: &FileObject,
    new: Option<fs::Owner>,
) -> Result<fs::Owner> {
    if let Some(new) = new {
        if !super::posix::owner_lives(user, new)? {
            return Err(error(Kernel::NoSuchProcess));
        }
        return Ok(file.set_owner(new));
    }
    let owner = file.owner();
    if super::posix::owner_lives(user, owner)? {
        Ok(owner)
    } else {
        Ok(fs::Owner { id: 0, ..owner })
    }
}

/// What the network capability in the caller's slot `slot` allows, if it
/// reaches `to` (ADR 0337): the local right reaches the networks this
/// machine is on, the send right those beyond them, and either the
/// machine itself.
///
/// A network space's capability reaches the space's own addresses and its
/// segments' with the send right, and what lies beyond the machine, through
/// a gateway or out, as the rights of the capability the space was made
/// from do (ADRs 0638, 0943). To a space the machine is one more computer
/// beside it, so its own addresses need the local right too (ADR 1311): but
/// for port 53 of a gateway, which is the machine's resolver.
fn network_to(
    user: &UserRef,
    slot: u32,
    socket: &inet::InetSocket,
    to: &inet::Given,
) -> Result<inet::Authority> {
    let (authority, space) = network(user, slot, Rights::NONE)?;
    same_space(socket, space.as_ref())?;
    let (rights, reach) = match &space {
        None => (authority.rights, net::reach(to.ip())),
        Some(space) => {
            if !authority.rights.contains(Rights::SEND) {
                return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
            }
            match net::space::route(space, to.ip(), to.port()) {
                // What reaches nothing, an internal segment's gateway's
                // ports but 53 among it, is refused by the socket's way, as
                // unreachable.
                // A LAN place is on its network itself (ADR 0944), past the
                // machine and its firewall, as its segment's maker asked.
                Routed::Loopback
                | Routed::Segment(_)
                | Routed::Lan(_)
                | Routed::Gateway(_, None)
                | Routed::Unreachable => return Ok(authority),
                Routed::Gateway(_, Some(_)) if to.port() == RESOLVER_PORT => {
                    (space.authority().rights, Reach::Own)
                }
                // The gateway carries it to the machine itself.
                Routed::Gateway(_, Some(_)) => (space.authority().rights, Reach::Local),
                Routed::Outside(_) => {
                    let reach = match net::reach(to.ip()) {
                        Reach::Own => Reach::Local,
                        reach => reach,
                    };
                    (space.authority().rights, reach)
                }
            }
        }
    };
    let (reaches, needs) = match reach {
        Reach::Own => {
            (rights.contains(Rights::SEND) || rights.contains(Rights::LOCAL), Rights::SEND)
        }
        Reach::Local => (rights.contains(Rights::LOCAL), Rights::LOCAL),
        Reach::Beyond => (rights.contains(Rights::SEND), Rights::SEND),
    };
    if !reaches {
        return Err(Kernel::MissingRights.status(u32::from(needs.bits())));
    }
    Ok(authority)
}

/// Whether `space`, the network space of the capability a socket's call
/// came through (none for a machine's), is the socket's own: wrong_kind
/// if it is not (ADR 0638).
fn same_space(socket: &inet::InetSocket, space: Option<&SpaceRef>) -> Result<()> {
    match (socket.space(), space) {
        (None, None) => Ok(()),
        (Some(own), Some(given)) if Arc::ptr_eq(&own, given) => Ok(()),
        _ => Err(error(Kernel::WrongKind)),
    }
}

/// The count `receive_from` and `receive_message` return for `received`:
/// with `flags`' whole_size, a datagram's whole size, as Linux's MSG_TRUNC
/// gives it (ADR 0496).
fn received_count(received: &inet::Received, flags: SocketFlags) -> u64 {
    let count =
        if flags.contains(SocketFlags::WHOLE_SIZE) { received.size } else { received.count };
    count as u64
}

/// A Unix socket's receive's count: with whole_size, a datagram's whole
/// size (a stream's is what came).
fn unix_count(received: &socket::Received, flags: SocketFlags) -> u64 {
    let count =
        if flags.contains(SocketFlags::WHOLE_SIZE) { received.size } else { received.count };
    count as u64
}

/// Receives from `socket`, the Unix socket of `file`, into `buffer`, with
/// `flags`, as radix-file(2)'s `receive_files` does: the files that come
/// go in the caller's free slots, whose numbers go into `slots`. Returns
/// what came, and how many files went in slots and how many were closed.
fn receive_unix(
    user: &UserRef,
    file: &FileRef,
    socket: &socket::Socket,
    buffer: UserBuffer,
    slots: UserBuffer,
    flags: SocketFlags,
) -> Result<(socket::Received, u32, u32)> {
    let (address, len) = user_range(buffer)?;
    if !slots.len.is_multiple_of(4) || !radix_ipc::range::user_bytes(slots.address, slots.len) {
        return Err(error(Kernel::BadAddress));
    }
    let mut put = |at: u32, slot: u32| {
        if !Arch::copy_to_user(slots.address + u64::from(at) * 4, &slot.to_le_bytes()) {
            return Err(error(Kernel::BadAddress));
        }
        Ok(())
    };
    let out = &mut UserOut { address, len };
    receive_unix_into(user, file, socket, out, (slots.len / 4, &mut put), flags)
}

/// [`receive_unix`] into `out`, with room for `slots.0` files, whose slots'
/// numbers `slots.1` takes in turn, with their place among them.
fn receive_unix_into(
    user: &UserRef,
    file: &FileRef,
    socket: &socket::Socket,
    out: &mut dyn radix_vfs::Out,
    slots: (u64, &mut dyn FnMut(u32, u32) -> Result<()>),
    flags: SocketFlags,
) -> Result<(socket::Received, u32, u32)> {
    let non_blocking = flags.contains(SocketFlags::DONT_WAIT) || file.description().non_blocking;
    let mut received = socket.receive(out, non_blocking, flags.contains(SocketFlags::PEEK))?;
    let close_on_exec = flags.contains(SocketFlags::CLOSE_ON_EXEC);
    let (files, lost) = match received.files.take() {
        Some(files) => install_received(user, files, slots, close_on_exec)?,
        None => (0, 0),
    };
    user.process.note_read(received.count as u64);
    Ok((received, files, lost))
}

/// Copies `bytes`, an Address, into the caller's `buffer`, as much as it
/// has room for.
fn put_address(bytes: [u8; radix_abi::network::Address::SIZE], buffer: UserBuffer) -> Result<()> {
    let (address, len) = user_range(buffer)?;
    let fits = &bytes[..bytes.len().min(len)];
    if !fits.is_empty() && !Arch::copy_to_user(address, fits) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(())
}

/// What the network capability in the caller's slot `slot` allows, if it
/// has the rights `needs`, and for a network space's the space: its range
/// of ports is all of them.
fn network(
    user: &UserRef,
    slot: u32,
    needs: Rights,
) -> Result<(inet::Authority, Option<SpaceRef>)> {
    let cap = objects::capability(user.cspace, slot)?;
    if cap.kind() == ObjectKind::NetworkSpace {
        let object = objects::lookup(user.cspace, slot, ObjectKind::NetworkSpace, needs)?.1;
        // A segment's capability is no network's.
        let Object::NetworkSpace(space) = object else { return Err(error(Kernel::WrongKind)) };
        let authority = inet::Authority { rights: cap.rights(), ports: Ranges::of(0, 65_536) };
        return Ok((authority, Some(space)));
    }
    cap.check(ObjectKind::Network, needs).map_err(cap_error)?;
    let (first, count) = cap.range().ok_or(error(Kernel::WrongKind))?;
    Ok((inet::Authority { rights: cap.rights(), ports: Ranges::of(first, count) }, None))
}

/// The address, radix-network(2)'s Address, the caller's `buffer` holds.
fn address_in(buffer: UserBuffer) -> Result<inet::Given> {
    let mut bytes = [0; radix_abi::network::Address::SIZE];
    if buffer.len != bytes.len() as u64 {
        return Err(error(Kernel::InvalidArgument));
    }
    if !radix_ipc::range::user_bytes(buffer.address, buffer.len)
        || !Arch::copy_from_user(&mut bytes, buffer.address)
    {
        return Err(error(Kernel::BadAddress));
    }
    inet::given_of(&bytes)
}

/// The files `send_files` sends: those whose slots the caller's `slots`
/// holds, u32 each, at most SEND_FILES_MAX; none if it holds none. Each
/// must be a file or directory capability with the copy right, and no
/// socket's.
fn files_to_send(user: &UserRef, slots: UserBuffer) -> Result<Option<pipe::Files>> {
    if !slots.len.is_multiple_of(4) {
        return Err(Kernel::InvalidArgument.status(1));
    }
    files_in_slots(user, slots.len / 4, |i| {
        let mut number = [0; 4];
        if !Arch::copy_from_user(&mut number, slots.address + i * 4) {
            return Err(error(Kernel::BadAddress));
        }
        Ok(u32::from_le_bytes(number))
    })
}

/// [`files_to_send`], for slots' numbers in the kernel's memory: the Linux
/// table's descriptors (ADR 0610).
pub(super) fn files_of_slots(user: &UserRef, slots: &[u32]) -> Result<Option<pipe::Files>> {
    files_in_slots(user, slots.len() as u64, |i| Ok(slots[i as usize]))
}

/// The files in the caller's `count` slots whose numbers `slot` gives in
/// turn, as [`files_to_send`] takes them.
fn files_in_slots(
    user: &UserRef,
    count: u64,
    slot: impl Fn(u64) -> Result<u32>,
) -> Result<Option<pipe::Files>> {
    if count > file::SEND_FILES_MAX {
        return Err(Kernel::InvalidArgument.status(1));
    }
    if count == 0 {
        return Ok(None);
    }
    let mut files = alloc::vec::Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    files.try_reserve_exact(count as usize).map_err(|_| error(Kernel::NoMemory))?;
    for i in 0..count {
        let number = slot(i)?;
        let is_file = |kind| matches!(kind, ObjectKind::File | ObjectKind::Directory);
        let mut place = None;
        let found = objects::find(user.cspace, number, is_file, &mut place)?;
        let kind = found.cap.kind();
        if !is_file(kind) {
            return Err(error(Kernel::WrongKind));
        }
        found.cap.check(kind, Rights::COPY).map_err(cap_error)?;
        let Some(Object::File(file) | Object::Directory(file)) = found.object.take() else {
            return Err(error(Kernel::Gone));
        };
        // Room was reserved above.
        let _ = files.push_within_capacity(pipe::Passed::new(kind, found.cap.rights(), file));
    }
    Ok(Some(files))
}

/// Puts each of `files`, received through a socket, in the caller's
/// lowest free slot from SLOT_FD_BASE below its limit of files, closed by
/// exec if `close_on_exec`, and writes the slots' numbers into its
/// `slots`, u32 each, while there is room there. Returns how many it put,
/// and how many it closed for want of room in `slots` or of a free slot.
fn install_received(
    user: &UserRef,
    files: pipe::Files,
    (room, put_slot): (u64, &mut dyn FnMut(u32, u32) -> Result<()>),
    close_on_exec: bool,
) -> Result<(u32, u32)> {
    let limit = user.process.posix.lock().limits.get(LimitKind::Files).current;
    let end = (u64::from(SLOT_FD_BASE) + limit).min(u64::from(MAX_SLOTS)) as u32;
    let (mut put, mut lost) = (0u32, 0u32);
    let mut from = SLOT_FD_BASE;
    for passed in files {
        if u64::from(put) == room {
            lost += 1;
            continue;
        }
        let installed = loop {
            let Some(claim) = claim_slot(user, from, end) else { break None };
            let slot = claim.slot();
            let to = SlotRef::new(user.cspace, slot);
            match install_file(
                user,
                to,
                passed.kind,
                passed.rights,
                passed.file().clone(),
                close_on_exec,
            ) {
                Ok(()) => break Some(slot),
                // Another thread's C library took it, for a call that
                // claims nothing here.
                Err(status) if status == error(Kernel::Occupied) => from = slot + 1,
                Err(_) => break None,
            }
        };
        let Some(slot) = installed else {
            lost += 1;
            continue;
        };
        put_slot(put, slot)?;
        put += 1;
        from = slot + 1;
    }
    // A Unix socket among them that was closed goes now, not at the
    // store's next change (`pipe::Passed`).
    fs::drop_deferred();
    Ok((put, lost))
}

/// A slot that a call under way is to fill. No new descriptor of another
/// call of the Linux table's, nor a file received, goes in it until this is
/// dropped.
pub(super) struct SlotClaim<'a> {
    user: &'a UserRef,
    slot: u32,
}

impl<'a> SlotClaim<'a> {
    /// Claims `slot`, empty or not, for a call that named it; none if it is
    /// to be another call's new descriptor.
    ///
    /// # Errors
    ///
    /// no_memory.
    pub(super) fn of_named(user: &'a UserRef, slot: u32) -> Result<Option<SlotClaim<'a>>> {
        let claimed = user.process.linux.claims.lock().claim_named(slot);
        // One made without a claim would give up the other call's.
        if claimed.map_err(|_| error(Kernel::NoMemory))? {
            Ok(Some(SlotClaim { user, slot }))
        } else {
            Ok(None)
        }
    }

    /// The slot.
    pub(super) fn slot(&self) -> u32 {
        self.slot
    }
}

impl Drop for SlotClaim<'_> {
    fn drop(&mut self) {
        self.user.process.linux.claims.lock().give_up(self.slot);
    }
}

/// Claims `slot`, which is to be empty, for an open that changes something
/// outside the program before it fills the slot: until what this returns
/// is dropped.
///
/// A native call names a slot that only the program's C library knows to
/// be taken, so without the claim a file that another thread receives
/// could go there meanwhile. The C library would then open again, and
/// with `O_EXCL` meet the file that its first try made (ADR 1456). The
/// Linux table claims the slot before it calls, so it gets none here.
///
/// # Errors
///
/// occupied if it is full or another call is to fill it, no_memory.
#[inline(never)]
fn set_aside<'a>(user: &'a UserRef, slot: u32, paths: Paths<'_>) -> Result<Option<SlotClaim<'a>>> {
    let claim = match paths {
        Paths::Given(_) => None,
        Paths::Caller => {
            let claimed = user.process.linux.claims.lock().claim(slot);
            if !claimed.map_err(|_| error(Kernel::NoMemory))? {
                return Err(error(Kernel::Occupied));
            }
            Some(SlotClaim { user, slot })
        }
    };
    must_be_empty(SlotRef::new(user.cspace, slot))?;
    Ok(claim)
}

/// Fails with occupied if the slot `to` is full, or as the capability
/// store does if there is none: for a call that would otherwise do its
/// work for nothing.
fn must_be_empty(to: SlotRef) -> Result<()> {
    match caps::get(to) {
        Err(CapError::Empty) => Ok(()),
        Ok(_) => Err(error(Kernel::Occupied)),
        Err(err) => Err(cap_error(err)),
    }
}

/// Claims the lowest free slot of the caller's space from `from` below
/// `end` ([`free_slot`]): none if there is none, or no memory to note the
/// claim.
pub(super) fn claim_slot(user: &UserRef, from: u32, end: u32) -> Option<SlotClaim<'_>> {
    loop {
        let slot = free_slot(user, from, end)?;
        if !user.process.linux.claims.lock().claim(slot).ok()? {
            continue;
        }
        let claim = SlotClaim { user, slot };
        // Another call may have filled it and given its claim up since it
        // was found free.
        if crate::caps::get(SlotRef::new(user.cspace, slot)) == Err(CapError::Empty) {
            return Some(claim);
        }
    }
}

/// The lowest free slot of the caller's space from `from` below `end` that
/// no call has claimed, growing the space when every slot it has is taken,
/// as the C library does for a new descriptor (radix-posix(7)).
fn free_slot(user: &UserRef, mut from: u32, end: u32) -> Option<u32> {
    while from < end {
        let (used, slots) = caps::store()
            .and_then(|store| Ok((store.used_slots(user.cspace, from)?, store.slots(user.cspace)?)))
            .ok()?;
        if from < slots {
            // Only the slots the space has count as free.
            let mut free = !(used | user.process.linux.claims.lock().among(from));
            if slots - from < 64 {
                free &= (1 << (slots - from)) - 1;
            }
            if free != 0 {
                let slot = from + free.trailing_zeros();
                return (slot < end).then_some(slot);
            }
            from += 64;
            if from < slots {
                continue;
            }
        }
        if slots >= MAX_SLOTS {
            return None;
        }
        user.process.grow((slots * 2).min(MAX_SLOTS)).ok()?;
    }
    None
}

/// radix-file(2)'s `lock` and `lock_holder`, on the file or directory
/// (of kind `kind`) `found` designates: `flock` locks directories too.
fn lock_method(
    user: &UserRef,
    found: &Found,
    kind: ObjectKind,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let (owner, lock_kind, start, length, wait) = if label == file::LOCK {
        let a = file::LockArgs::decode(args)?;
        (a.owner, a.kind, a.start, a.length, a.wait)
    } else {
        let a = file::LockHolderArgs::decode(args)?;
        (a.owner, a.kind, a.start, a.length, false)
    };
    let space = match owner {
        LockOwner::Description => locks::Space::Whole,
        LockOwner::Process | LockOwner::DescriptionRange => locks::Space::Range,
    };
    let wanted = match lock_kind {
        LockKind::None => None,
        LockKind::Shared => Some(locks::Kind::Shared),
        LockKind::Exclusive => Some(locks::Kind::Exclusive),
    };
    // A range lock needs the right to do what it guards, as POSIX's need
    // the descriptor open for reading or writing. One on the whole file
    // needs either, so that who may do nothing to a file keeps nobody else
    // from it.
    let needs = match (space, wanted) {
        (locks::Space::Range, Some(locks::Kind::Shared)) if label == file::LOCK => Rights::READ,
        (locks::Space::Range, Some(locks::Kind::Exclusive)) if label == file::LOCK => Rights::WRITE,
        _ => Rights::NONE,
    };
    let file = match kind {
        ObjectKind::File => file_of(found, needs)?,
        _ => directory_of(found, needs)?,
    };
    let either = Rights::READ.union(Rights::WRITE);
    if label == file::LOCK && wanted.is_some() && found.cap.rights().intersection(either).is_empty()
    {
        return Err(cap_error(CapError::MissingRights(Rights::READ)));
    }
    let (start, end) = match space {
        locks::Space::Whole => (0, u64::MAX),
        locks::Space::Range if length == 0 => (start, u64::MAX),
        locks::Space::Range => {
            (start, start.checked_add(length - 1).ok_or(Kernel::InvalidArgument.status(3))?)
        }
    };
    let process = &user.process;
    let lock = locks::Lock {
        owner: match owner {
            LockOwner::Process => locks::Owner::Process(process.number()),
            _ => locks::Owner::Description(file.address()),
        },
        space,
        kind: wanted.unwrap_or(locks::Kind::Shared),
        start,
        end,
    };
    if label == file::LOCK {
        if wanted.is_some() {
            match lock.owner {
                locks::Owner::Process(_) => process.note_record_locks(),
                locks::Owner::Description(_) => file.note_locked(),
            }
        }
        locks::lock(&file.at.node, lock, wanted, wait, process.number())?;
        return answer(label, 0, [0; 8]);
    }
    let results = match wanted.and_then(|_| locks::holder(&file.at.node, &lock)) {
        None => file::LockHolderResults { kind: LockKind::None, start: 0, length: 0, process: 0 },
        Some(held) => file::LockHolderResults {
            kind: match held.kind {
                locks::Kind::Shared => LockKind::Shared,
                locks::Kind::Exclusive => LockKind::Exclusive,
            },
            start: held.start,
            length: if held.end == u64::MAX { 0 } else { held.end - held.start + 1 },
            process: match held.owner {
                locks::Owner::Process(number) => number,
                locks::Owner::Description(_) => u64::MAX,
            },
        },
    };
    answer(label, file::LockHolderResults::WORDS, results.encode())
}

/// What a file's reads and writes go to.
enum Target<'a> {
    /// An end of a pipe.
    Pipe(&'a pipe::End),
    /// A socket of the Unix family.
    Socket(&'a socket::Socket),
    /// A network socket.
    Inet(&'a inet::InetSocket),
    /// A side of a terminal.
    Tty(&'a tty::Handle),
    /// A watch file.
    Watch,
    /// `/devices/kmsg`.
    Kmsg,
    /// An input file (ADR 0706).
    Input,
    /// A connection of `/devices/fuse`.
    Fuse,
    /// The program's end of a tunnel.
    Tunnel,
    /// A packet capture's file.
    Capture,
    /// A sound output, or `speech`.
    Audio,
    /// `/devices/crashes` (ADR 0530).
    Crashes,
    /// A holder's file of `/devices/display` (ADR 0700).
    Display,
    /// `/kernel/device_changes` (ADR 0821).
    DeviceChanges,
    /// `/kernel/supply_changes` (ADR 1136).
    SupplyChanges,
    /// `/devices/ipmi0` (ADR 0661).
    Ipmi,
    /// `/devices/tpm0` (ADR 0972).
    Tpm,
    /// The packets of a phone, a smart card reader or a security key (ADR
    /// 1232, ADR 0988).
    UsbPackets(&'a fs::usb_packets::Opened),
    /// An event counter (ADR 0613).
    Counter(&'a fs::counter::Counter),
    /// A timer file (ADR 0613).
    TimerFile(&'a fs::timer_file::TimerFile),
    /// A signal file (ADR 0613).
    SignalFile(&'a fs::signal_file::SignalFile),
    /// A process file (ADR 0613).
    ProcessFile,
    /// A file of the tree, through its node.
    Node,
}

fn target(file: &FileObject) -> Target<'_> {
    if let Some(end) = file.pipe_end() {
        Target::Pipe(end)
    } else if let Some(socket) = file.socket() {
        Target::Socket(socket)
    } else if let Some(socket) = file.inet() {
        Target::Inet(socket)
    } else if let Some(handle) = file.tty_handle() {
        Target::Tty(handle)
    } else if file.watch_file().is_some() {
        Target::Watch
    } else if file.is_kmsg() {
        Target::Kmsg
    } else if file.is_input() {
        Target::Input
    } else if file.fuse_channel().is_some() {
        Target::Fuse
    } else if file.is_tunnel() {
        Target::Tunnel
    } else if file.is_capture() {
        Target::Capture
    } else if file.is_audio() {
        Target::Audio
    } else if file.is_crashes() {
        Target::Crashes
    } else if file.is_display() {
        Target::Display
    } else if file.is_device_changes() {
        Target::DeviceChanges
    } else if file.is_supply_changes() {
        Target::SupplyChanges
    } else if file.is_ipmi() {
        Target::Ipmi
    } else if file.is_tpm() {
        Target::Tpm
    } else if let Some(opened) = file.usb_packets() {
        Target::UsbPackets(opened)
    } else if let Some(counter) = file.counter() {
        Target::Counter(counter)
    } else if let Some(timer) = file.timer_file() {
        Target::TimerFile(timer)
    } else if let Some(signals) = file.signal_file() {
        Target::SignalFile(signals)
    } else if file.process_file().is_some() {
        Target::ProcessFile
    } else {
        Target::Node
    }
}

/// Reads from `file` into the caller's `len` bytes at `address`, checked
/// already: from `offset`, or at CURRENT from the description's offset,
/// which moves past what was read. A pipe or a terminal takes any offset,
/// and waits for something to read unless the description is non-blocking
/// or `never_wait`.
#[inline]
pub fn read(
    user: &UserThread,
    file: &FileObject,
    offset: u64,
    address: u64,
    len: usize,
    never_wait: bool,
) -> Result<u64> {
    read_into(user, file, offset, &mut UserOut { address, len }, never_wait)
}

/// [`read`] into `out`, which is the caller's memory in one buffer or
/// several. Always inlined, so that a plain `read` costs no call more
/// than it did before `readv` shared it.
#[inline(always)]
fn read_into(
    user: &UserThread,
    file: &FileObject,
    offset: u64,
    out: &mut dyn Out,
    never_wait: bool,
) -> Result<u64> {
    // A positioned read of a plain file changes nothing of its
    // description; any other read does.
    if file.is_special() || offset == file::CURRENT {
        file.touch();
    }
    if file.is_special() {
        let read = read_special(user, file, out, never_wait)?;
        user.process.note_read(read);
        return Ok(read);
    }
    let read = if offset == file::CURRENT {
        let mut at = file.offset.lock();
        let read = file.at.node.read(*at, out);
        if let Ok(n) = read {
            *at += n as u64;
        }
        read
    } else {
        file.at.node.read(offset, out)
    };
    let read = read.map_err(fs::status)? as u64;
    user.process.note_read(read);
    if read > 0 && notify::watched() {
        notify::of_file(file, IN_ACCESS);
    }
    Ok(read)
}

/// `read` on the file `found` designates, into the caller's `buffers` as
/// one: for the Linux table's `readv` (ADR 0611), whose buffers of one
/// call are a single read, as a pipe or a file sees it.
pub(super) fn read_buffers(
    user: &UserRef,
    found: &Found,
    offset: u64,
    buffers: &mut Buffers<'_>,
) -> Result<u64> {
    read_into(user, file_of(found, Rights::READ)?, offset, buffers, false)
}

/// [`read`] from a pipe or a terminal: kept out of line, so that reads of
/// files, which are most of them, skip its frame.
#[inline(never)]
fn read_special(
    user: &UserThread,
    file: &FileObject,
    out: &mut dyn Out,
    never_wait: bool,
) -> Result<u64> {
    let non_blocking = never_wait || file.description().non_blocking;
    match target(file) {
        Target::Pipe(end) => end.pipe().read(out, non_blocking).map(|n| n as u64),
        // A read of no bytes takes no record, as Linux's.
        Target::Socket(socket) if out.is_empty() && socket.keeps_records() => Ok(0),
        Target::Socket(socket) => socket.receive(out, non_blocking, false).map(|mut received| {
            received.close_files();
            received.count as u64
        }),
        Target::Inet(socket) => socket.receive(out, non_blocking, false).map(|r| r.count as u64),
        Target::Tty(handle) => handle.read(user, out, non_blocking).map(|n| n as u64),
        Target::Watch => fs::watch_file::read(file, out, non_blocking).map(|n| n as u64),
        Target::Kmsg => fs::kmsg::read(file, out, non_blocking).map(|n| n as u64),
        Target::Input => crate::input::read(file, out, non_blocking).map(|n| n as u64),
        Target::Fuse => fs::fuse::read(file, out, non_blocking).map(|n| n as u64),
        Target::Tunnel => fs::tunnel::read(file, out, non_blocking).map(|n| n as u64),
        Target::Capture => fs::capture::read(file, out, non_blocking).map(|n| n as u64),
        Target::Crashes => fs::crashes::read(file, out, non_blocking).map(|n| n as u64),
        Target::Display => crate::display::read(file, out, non_blocking).map(|n| n as u64),
        Target::DeviceChanges => fs::device_changes::DEVICES.read(file, out).map(|n| n as u64),
        Target::SupplyChanges => fs::device_changes::SUPPLIES.read(file, out).map(|n| n as u64),
        Target::Counter(counter) => counter.read(out, non_blocking).map(|n| n as u64),
        Target::TimerFile(timer) => timer.read(out, non_blocking).map(|n| n as u64),
        Target::SignalFile(signals) => signals.read(user, out, non_blocking).map(|n| n as u64),
        Target::UsbPackets(opened) => fs::usb_packets::read(opened, out).map(|n| n as u64),
        Target::Tpm => fs::tpm::read(file, out).map(|n| n as u64),
        Target::ProcessFile | Target::Ipmi => Err(error(Kernel::InvalidArgument)),
        Target::Audio | Target::Node => Ok(0),
    }
}

/// Writes the caller's `len` bytes at `address` to `file`: at `offset`,
/// or at CURRENT at the description's offset (the end of the file if it
/// appends), which moves past what was written. A pipe or a terminal
/// takes any offset, and waits for room as [`read`] waits.
#[inline]
pub fn write(
    user: &UserThread,
    file: &FileObject,
    offset: u64,
    address: u64,
    len: usize,
    never_wait: bool,
) -> Result<u64> {
    write_from(user, file, offset, &UserIn { address, len }, never_wait, false)
}

/// [`write`] of `data`, which is the caller's memory in one buffer or
/// several. With `appends` a write at CURRENT goes to the end of the
/// file as an appending description's does, which is what Linux's
/// RWF_APPEND asks of one call; the description's offset then moves to
/// the new end. Always inlined, as [`read_into`] is.
#[inline(always)]
fn write_from(
    user: &UserThread,
    file: &FileObject,
    offset: u64,
    data: &dyn In,
    never_wait: bool,
    appends: bool,
) -> Result<u64> {
    // As in `read_into`: a positioned write of a plain file changes its
    // contents, not its description.
    if file.is_special() || offset == file::CURRENT {
        file.touch();
    }
    if file.is_special() {
        let written = write_special(user, file, data, never_wait)?;
        user.process.note_written(written);
        return Ok(written);
    }
    file.at.writable().map_err(fs::status)?;
    let node = &file.at.node;
    let len = data.len();
    if len > 0 {
        changes_contents(file)?;
    }
    let written = if offset != file::CURRENT {
        let starts_at = || if offset == file::APPEND { node.stat().size } else { offset };
        write_within(node, offset, data, within_file_size(user, len, starts_at)?)?
    } else {
        let mut at = file.offset.lock();
        if appends || file.description().append {
            // Another appender may move the end between this size and the
            // write, which matters only at the limit: the write may then
            // end a little past it.
            let room = within_file_size(user, len, || node.stat().size)?;
            let written = write_within(node, file::APPEND, data, room)?;
            *at = node.stat().size;
            written
        } else {
            let room = within_file_size(user, len, || *at)?;
            let written = write_within(node, *at, data, room)?;
            *at += written as u64;
            written
        }
    } as u64;
    // With no lock held: the writeback thread may need the file's.
    fs::writeback::throttle();
    user.process.note_written(written);
    if written > 0 && notify::watched() {
        notify::of_file(file, IN_MODIFY);
    }
    Ok(written)
}

/// What each change of `file`'s contents or size makes first
/// ([`Location::contents_change`]).
#[inline]
pub(super) fn changes_contents(file: &FileObject) -> Result<()> {
    file.at.contents_change(file.name.map.is_some()).map_err(fs::status)
}

/// Writes the first `room` bytes of `data` to `node` at `offset`.
fn write_within(node: &NodeRef, offset: u64, data: &dyn In, room: usize) -> Result<usize> {
    if room == data.len() {
        return node.write(offset, data).map_err(fs::status);
    }
    node.write(offset, &Cut { data, len: room }).map_err(fs::status)
}

/// `write` on the file `found` designates, from the caller's `buffers` as
/// one: for the Linux table's `writev` (ADR 0611), whose buffers of one
/// call are a single write, which a pipe keeps whole up to PIPE_BUF
/// bytes. `appends` is [`write_from`]'s.
pub(super) fn write_buffers(
    user: &UserRef,
    found: &Found,
    offset: u64,
    buffers: &Buffers<'_>,
    appends: bool,
) -> Result<u64> {
    write_from(user, file_of(found, Rights::WRITE)?, offset, buffers, false, appends)
}

/// How many of `len` bytes may be written at the position `pos` gives
/// under the caller's RLIMIT_FSIZE, as Linux's `generic_write_check_limits`
/// decides: all of them without a limit, otherwise as many as end at the
/// limit. A write that starts at or past the limit raises SIGXFSZ and fails
/// with too_big; a write of no bytes is never refused. `pos` is called
/// only under a limit, since the end of a file costs a `stat` to find.
fn within_file_size(user: &UserThread, len: usize, pos: impl FnOnce() -> u64) -> Result<usize> {
    let limit = user.process.file_size_limit();
    if limit == UNLIMITED || len == 0 {
        return Ok(len);
    }
    let pos = pos();
    if pos >= limit {
        return Err(over_file_size());
    }
    Ok(usize::try_from(limit - pos).map_or(len, |room| room.min(len)))
}

/// Whether making the file `node` `size` bytes long stays within the
/// caller's RLIMIT_FSIZE, as Linux's `inode_newsize_ok` asks: a file may
/// always be cut, or grown up to the limit. Growing it past raises SIGXFSZ
/// and fails with too_big.
fn grows_within_file_size(user: &UserThread, node: &NodeRef, size: u64) -> Result<()> {
    if size <= user.process.file_size_limit() || size <= node.stat().size {
        return Ok(());
    }
    Err(over_file_size())
}

/// The failure of a write or a growth past RLIMIT_FSIZE: SIGXFSZ for the
/// calling thread, and too_big. The signal's default action ends the
/// process; one that ignores it sees the failure.
fn over_file_size() -> radix_abi::Status {
    super::posix::signal::raise_current(SIGXFSZ);
    FileError::TooBig.status(0)
}

/// [`write`] to a pipe or a terminal, kept out of line as [`read_special`]
/// is.
#[inline(never)]
fn write_special(
    user: &UserThread,
    file: &FileObject,
    data: &dyn In,
    never_wait: bool,
) -> Result<u64> {
    let non_blocking = never_wait || file.description().non_blocking;
    match target(file) {
        Target::Pipe(end) => end.pipe().write(data, non_blocking, true).map(|n| n as u64),
        Target::Socket(socket) => {
            let sender = socket::Peer::of(&user.process);
            socket.send(data, None, sender, non_blocking, true).map(|n| n as u64)
        }
        Target::Inet(socket) => socket.send(data, None, non_blocking, true).map(|n| n as u64),
        Target::Tty(handle) => handle.write(user, data, non_blocking).map(|n| n as u64),
        Target::Kmsg => fs::kmsg::write(data).map(|n| n as u64),
        Target::Fuse => fs::fuse::write(file, data).map(|n| n as u64),
        Target::Tunnel => fs::tunnel::write(file, data).map(|n| n as u64),
        Target::Capture => Err(error(Kernel::NotSupported)),
        Target::Audio => crate::audio::write(file, data, non_blocking).map(|n| n as u64),
        Target::Input
        | Target::Crashes
        | Target::Display
        | Target::DeviceChanges
        | Target::SupplyChanges
        | Target::Watch
        | Target::Ipmi => Err(error(Kernel::InvalidArgument)),
        Target::Tpm => fs::tpm::write(file, data).map(|n| n as u64),
        Target::UsbPackets(opened) => fs::usb_packets::write(opened, data).map(|n| n as u64),
        Target::Counter(counter) => counter.write(data, non_blocking).map(|n| n as u64),
        Target::TimerFile(_) | Target::SignalFile(_) | Target::ProcessFile => {
            Err(error(Kernel::InvalidArgument))
        }
        Target::Node => Ok(0),
    }
}

/// `seek`: moves `file`'s offset `offset` bytes from where `whence` says.
fn seek(file: &FileObject, offset: i64, whence: Whence) -> Result<u64> {
    file.touch();
    match target(file) {
        Target::Node => {}
        Target::Kmsg => return fs::kmsg::seek(file, offset, whence),
        _ => return Err(error(Kernel::NotSeekable)),
    }
    let mut at = file.offset.lock();
    let base = match whence {
        Whence::Start => 0,
        Whence::Current => *at,
        Whence::End => file.at.node.stat().size,
    };
    let new = i128::from(base) + i128::from(offset);
    if !(0..=i128::from(i64::MAX)).contains(&new) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    *at = new as u64;
    Ok(*at)
}

/// Whether `at` is `/devices/null` or `/devices/zero`, which take writes
/// on a read-only place too: what is written to them goes nowhere, so a
/// service that holds its `/devices` read-only, as one with `files.disks
/// = "read"` does, still sends its output to the null device (ADR 0473),
/// as a read-only mount's on Linux would.
fn writes_go_nowhere(at: &Location) -> bool {
    use radix_vfs::synthetic::{Null, Zero};
    let node = at.node.as_any();
    at.mount.fs.kind() == FsKind::Dev && (node.is::<Null>() || node.is::<Zero>())
}

/// What the node `at` opened stands for, when it is a filesystem's named
/// pipe (an end of its pipe, opened with `rights`), device node (the
/// device, which the kernel must have) or socket's name (which no open
/// takes: no_device, ENXIO); none for any other node. `kind` is the
/// node's.
fn stands_for(
    at: &Location,
    kind: Kind,
    rights: Rights,
    non_blocking: bool,
) -> Result<Option<NodeRef>> {
    // The kernel's own trees hold their devices themselves: a node of
    // `/devices`, and `/kernel/device_changes`, is what an open of it gets.
    if !matches!(kind, Kind::Pipe | Kind::CharDevice | Kind::BlockDevice | Kind::Socket)
        || matches!(at.mount.fs.kind(), FsKind::Dev | FsKind::Sys | FsKind::Pipe)
        || pipe::end_of(&at.node).is_some()
        || socket::socket_of(&at.node).is_some()
    {
        return Ok(None);
    }
    let no_device = || radix_abi::errors::File::NoDevice.status(0);
    // A filesystem a program serves is never a way to the kernel's
    // devices: its device nodes are denied, as on a Linux mount with
    // `nodev` (ADR 0226).
    if at.mount.fs.kind() == FsKind::Fuse && matches!(kind, Kind::CharDevice | Kind::BlockDevice) {
        return Err(radix_abi::errors::File::Denied.status(0));
    }
    match kind {
        Kind::Pipe => {
            let (read, write) = (rights.contains(Rights::READ), rights.contains(Rights::WRITE));
            pipe::open_named(at, read, write, non_blocking).map(Some)
        }
        Kind::Socket => Err(no_device()),
        _ => {
            let device = fs::devfs::by_number(kind, at.node.stat().device).ok_or_else(no_device)?;
            Ok(Some(device.open(want_of(rights)).map_err(fs::status)?.unwrap_or(device)))
        }
    }
}

/// The read and write bits of [`want`] that `rights` give an open.
fn want_of(rights: Rights) -> u16 {
    let read = if rights.contains(Rights::READ) { want::READ } else { 0 };
    let write = if rights.contains(Rights::WRITE) { want::WRITE } else { 0 };
    read | write
}

/// A filesystem error as a status, with what a filesystem does not do
/// (FAT's hard links or device nodes) refused as Linux does it: EPERM.
fn refused_as_not_permitted(err: radix_vfs::Error) -> radix_abi::Status {
    match err {
        radix_vfs::Error::NotSupported => error(Kernel::NotPermitted),
        err => fs::status(err),
    }
}

/// Writes what `node`, on `mount`, is to the caller's `buffer` as a
/// FileStatus, as a capability with the user map `map` shows it to the
/// caller `me`, who asked first ([`radix_vfs::Node::ask`]).
fn put_status(
    me: &Caller,
    map: Option<&UserMapRef>,
    mount: &Mount,
    node: &NodeRef,
    buffer: UserBuffer,
) -> Result<()> {
    let (address, len) = user_range(buffer)?;
    if len < directory::FileStatus::SIZE {
        return Err(error(Kernel::InvalidArgument));
    }
    let bytes = status_bytes(me, map, mount, node);
    UserOut { address, len }.put(0, &bytes).map_err(fs::status)
}

/// The status of what `path` names beneath the directory `found` holds,
/// in the kernel's memory: radix-directory(2)'s `stat`, with its checks,
/// for the Linux table's `unlink` and `rmdir`, which must know what they
/// would remove (ADR 0611). A link is not followed unless `follow`.
pub(super) fn status_given(
    found: &Found,
    path: &[u8],
    follow: bool,
) -> Result<[u8; directory::FileStatus::SIZE]> {
    let me = Caller::new();
    let dir = directory_of(found, Rights::READ)?;
    let mut taken = Path::Empty;
    let path =
        taken.take(UserBuffer { address: 0, len: path.len() as u64 }, Paths::Given(&[path]))?;
    let who = who(&me, found.cap.rights(), dir)?;
    let map = dir.name.map.as_ref();
    vfs()?
        .look_at(&who, &dir.at, path.as_str()?, follow, |mount, node| {
            node.ask(false).map_err(fs::status)?;
            Ok(status_bytes(&me, map, mount, node))
        })
        .map_err(fs::status)?
}

/// The target of the symbolic link `path` names beneath the directory
/// `found` holds, in the kernel's memory, or none when `path` is not a
/// link: radix-directory(2)'s `read_link`, with its checks, for the Linux
/// table, which follows a chain of links to a process's own descriptor
/// link with it (ADR 0648).
pub(super) fn link_given(found: &Found, path: &[u8]) -> Result<Option<radix_vfs::KVec<u8>>> {
    let me = Caller::new();
    let dir = directory_of(found, Rights::READ)?;
    let mut taken = Path::Empty;
    let path =
        taken.take(UserBuffer { address: 0, len: path.len() as u64 }, Paths::Given(&[path]))?;
    let who = who(&me, found.cap.rights(), dir)?;
    vfs()?
        .look_at(&who, &dir.at, path.as_str()?, false, |_, node| {
            if node.kind() == Kind::Symlink {
                radix_vfs::link_target(&**node).map(Some)
            } else {
                Ok(None)
            }
        })
        .and_then(|target| target)
        .map_err(fs::status)
}

/// The file `path` names beneath the directory `found` holds, through a
/// link at its end if `follow`, with no right to it and in no slot: the
/// program of the Linux table's `execve` that its caller may not read,
/// which exec checks (ADR 1346). As an open that asks for no right, it
/// finds plain files and directories alone.
pub(super) fn program_given(found: &Found, path: &[u8], follow: bool) -> Result<FileRef> {
    let me = Caller::new();
    let dir = directory_of(found, Rights::READ)?;
    let mut taken = Path::Empty;
    let path =
        taken.take(UserBuffer { address: 0, len: path.len() as u64 }, Paths::Given(&[path]))?;
    let flags = VfsOpen { no_follow: !follow, ..VfsOpen::default() };
    let who = who(&me, found.cap.rights(), dir)?;
    let at = vfs()?.open(&who, &dir.at, path.as_str()?, flags).map_err(fs::status)?;
    let from = Some((&dir.opened, path.bytes()));
    FileObject::opened(at, Description::default(), from, dir.name.clone())
        .ok_or(error(Kernel::NoMemory))
}

/// What `node`, on `mount`, is, as a FileStatus, as a capability with
/// the user map `map` shows it to the caller `me` ([`shown`]), who asked
/// first ([`radix_vfs::Node::ask`]).
fn status_bytes(
    me: &Caller,
    map: Option<&UserMapRef>,
    mount: &Mount,
    node: &NodeRef,
) -> [u8; directory::FileStatus::SIZE] {
    use directory::FileStatus as S;
    let (mut stat, mount) = (node.stat_kept(), mount.id);
    let access = shown(me, map, node, &mut stat);
    let mut bytes = [0u8; S::SIZE];
    for (at, value) in [
        (S::OFFSET_SIZE, stat.size),
        (S::OFFSET_ALLOCATED, stat.allocated),
        (S::OFFSET_ID, stat.id),
        (S::OFFSET_MOUNT, mount),
        (S::OFFSET_CREATED, stat.created),
        (S::OFFSET_MODIFIED, stat.modified),
        (S::OFFSET_ACCESSED, stat.accessed),
        (S::OFFSET_CHANGED, stat.changed),
        (S::OFFSET_DEVICE, stat.device),
    ] {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    for (at, value) in [
        (S::OFFSET_LINKS, stat.links),
        (S::OFFSET_OWNER, access.owner),
        (S::OFFSET_GROUP, access.group),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[S::OFFSET_MODE..S::OFFSET_MODE + 2].copy_from_slice(&access.mode.to_le_bytes());
    bytes[S::OFFSET_KIND] = file_kind(stat.kind).raw();
    bytes
}

/// What `node`, whose status is `stat`, shows the caller `me` through a
/// capability with the user map `map` (ADR 0632): the owner, group and mode
/// of its record, and the kind and device numbers it names, which go in
/// `stat`; or with no record, its real owner and group as the map shows
/// them and its real mode. A caller in a map made below `map` sees the
/// owner and group by its own map's ids, 65534 for one it has none for
/// ([`radix_vfs::owners::InsideWho::seen`]). Without a map, the real owner
/// and group, which a caller in a map it made below the machine's sees by
/// its own ids ([`radix_vfs::owners::lift_real`]).
/// The node is never changed: only what is copied out.
fn shown(
    me: &Caller,
    map: Option<&UserMapRef>,
    node: &NodeRef,
    stat: &mut radix_vfs::Stat,
) -> Access {
    let Some(map) = map else {
        // No map on the capability: the real ids, as the caller's own map
        // numbers them if it made one below the machine's. Inline: this is
        // every `stat` of a program outside a container.
        let real = node.access();
        return match me.machine_map() {
            None => real,
            Some(own) => radix_vfs::owners::lift_real(own, real),
        };
    };
    shown_through(me, map, node, stat)
}

/// [`shown`] through a capability with the user map `map`. Out of line:
/// what the caller is inside the map is not in the frame of every `stat`
/// (ADR 0058).
#[inline(never)]
fn shown_through(
    me: &Caller,
    map: &UserMapRef,
    node: &NodeRef,
    stat: &mut radix_vfs::Stat,
) -> Access {
    if let Some(record) = node.owner_record()
        && let Some(kind) = record.kind
    {
        stat.kind = kind;
        stat.device = match kind {
            Kind::BlockDevice | Kind::CharDevice => {
                radix_vfs::device_number(record.major, record.minor)
            }
            _ => 0,
        };
    }
    me.inside(map).seen(&**node)
}

/// Writes what Btrfs keeps of a subvolume to `out`, as a SubvolumeInfo
/// and then as much of its name as fits.
#[inline(never)]
fn put_subvolume(info: &radix_vfs::Subvolume, mut out: UserOut) -> Result<()> {
    use directory::SubvolumeInfo as S;
    let mut bytes = [0u8; S::SIZE];
    for (at, value) in [
        (S::OFFSET_ID, info.id),
        (S::OFFSET_PARENT, info.parent),
        (S::OFFSET_DIRECTORY, info.directory),
        (S::OFFSET_GENERATION, info.generation),
        (S::OFFSET_FLAGS, info.flags),
        (S::OFFSET_CHANGED_TRANSACTION, info.changed_transaction),
        (S::OFFSET_MADE_TRANSACTION, info.made_transaction),
        (S::OFFSET_SENT_TRANSACTION, info.sent_transaction),
        (S::OFFSET_RECEIVED_TRANSACTION, info.received_transaction),
        (S::OFFSET_CHANGED, info.changed),
        (S::OFFSET_MADE, info.made),
        (S::OFFSET_SENT, info.sent),
        (S::OFFSET_RECEIVED, info.received),
        (S::OFFSET_NAME_LENGTH, info.name.len() as u64),
    ] {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    for (at, uuid) in [
        (S::OFFSET_UUID, &info.uuid),
        (S::OFFSET_PARENT_UUID, &info.parent_uuid),
        (S::OFFSET_RECEIVED_UUID, &info.received_uuid),
    ] {
        bytes[at..at + 16].copy_from_slice(uuid);
    }
    out.put(0, &bytes).map_err(fs::status)?;
    let room = out.len.saturating_sub(S::SIZE).min(info.name.len());
    if room == 0 {
        return Ok(());
    }
    out.put(S::SIZE, &info.name[..room]).map_err(fs::status)
}

/// Writes what a scrub read and found to `out`, as a ScrubProgress.
fn put_scrub(counts: &radix_vfs::Scrub, mut out: UserOut) -> Result<()> {
    use directory::ScrubProgress as P;
    let mut bytes = [0u8; P::SIZE];
    for (at, value) in [
        (P::OFFSET_DATA_EXTENTS, counts.data_extents),
        (P::OFFSET_TREE_EXTENTS, counts.tree_extents),
        (P::OFFSET_DATA_BYTES, counts.data_bytes),
        (P::OFFSET_TREE_BYTES, counts.tree_bytes),
        (P::OFFSET_READ_ERRORS, counts.read_errors),
        (P::OFFSET_CSUM_ERRORS, counts.csum_errors),
        (P::OFFSET_VERIFY_ERRORS, counts.verify_errors),
        (P::OFFSET_NO_CSUM, counts.no_csum),
        (P::OFFSET_CSUM_DISCARDS, counts.csum_discards),
        (P::OFFSET_SUPER_ERRORS, counts.super_errors),
        (P::OFFSET_MALLOC_ERRORS, counts.malloc_errors),
        (P::OFFSET_UNCORRECTABLE_ERRORS, counts.uncorrectable_errors),
        (P::OFFSET_CORRECTED_ERRORS, counts.corrected_errors),
        (P::OFFSET_LAST_PHYSICAL, counts.last_physical),
        (P::OFFSET_UNVERIFIED_ERRORS, counts.unverified_errors),
    ] {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    bytes[P::OFFSET_FSID..P::OFFSET_FSID + 16].copy_from_slice(&counts.fsid);
    out.put(0, &bytes).map_err(fs::status)
}

/// The directory's `check_access` with `args`, for the caller `me`: its own
/// credentials, or [`Caller::real`], as Linux's `access` asks.
#[inline(never)]
pub(super) fn check_access_as(
    me: &Caller,
    found: &Found,
    args: &[u64; 8],
    paths: Paths<'_>,
) -> Result<()> {
    let a = directory::CheckAccessArgs::decode(args)?;
    let dir = directory_of(found, Rights::READ)?;
    let asked = [
        (directory::READ_OK, want::READ),
        (directory::WRITE_OK, want::WRITE),
        (directory::EXECUTE_OK, want::EXECUTE),
    ];
    if a.want & !asked.iter().fold(0, |all, (bit, _)| all | bit) != 0 {
        return Err(Kernel::InvalidArgument.status(2));
    }
    let wanted = asked.iter().filter(|(bit, _)| a.want & bit != 0).fold(0, |w, (_, b)| w | b);
    let mut path = Path::Empty;
    let path = path.take(a.path, paths)?;
    let who = who(me, found.cap.rights(), dir)?;
    let at = resolve(&who, &dir.at, path.as_str()?, a.flags)?;
    check_access(&who, &at, wanted)
}

/// `check_access` of `at`, which `who` resolved: whether it may do what
/// `wanted`, as [`want`]'s bits, asks. A view's folder is checked as the
/// directory under it is (ADR 0640). Out of line, so that its places are
/// not in the frame every directory method shares.
#[inline(never)]
fn check_access(who: &Who, at: &Location, wanted: u16) -> Result<()> {
    let below = at.under();
    let at = below.as_ref().unwrap_or(at);
    // A device, pipe or socket is written elsewhere than its mount, as
    // access(2) has it on Linux.
    let kind = at.node.kind();
    let elsewhere =
        matches!(kind, Kind::CharDevice | Kind::BlockDevice | Kind::Pipe | Kind::Socket);
    if wanted & want::WRITE != 0 && !elsewhere {
        at.writable().map_err(fs::status)?;
    }
    if wanted != 0 {
        who.check(&*at.node, wanted).map_err(fs::status)?;
    }
    Ok(())
}

/// Where `path` leads from `at`, following a symbolic link that is its
/// last name unless `flags` says no_follow.
pub(super) fn resolve(who: &Who, at: &Location, path: &str, flags: PathFlags) -> Result<Location> {
    let vfs = vfs()?;
    if flags.contains(PathFlags::NO_FOLLOW) {
        vfs.resolve_link(who, at, path)
    } else {
        vfs.resolve(who, at, path)
    }
    .map_err(fs::status)
}

/// `set_times`: sets the times of the node at `at` for `who`, TIME_NOW
/// meaning now and TIME_OMIT leaving one as it is. Times it gives need
/// the node's owner, and now its owner or write permission
/// ([`Who::may_set_times`]). A node that keeps no times refuses with
/// not_permitted, as Linux does a file whose times a process may not set.
/// A view's folder's are the directory's under it (ADR 0640).
fn set_times(who: &Who, at: &Location, accessed: u64, modified: u64) -> Result<()> {
    let below = at.under();
    let at = below.as_ref().unwrap_or(at);
    let now = radix_vfs::now();
    let given = [accessed, modified].iter().any(|&t| t != file::TIME_NOW && t != file::TIME_OMIT);
    let time = |t: u64| match t {
        file::TIME_OMIT => None,
        file::TIME_NOW => Some(now),
        t => Some(t),
    };
    let (accessed, modified) = (time(accessed), time(modified));
    if accessed.is_none() && modified.is_none() {
        return Ok(());
    }
    at.writable().map_err(fs::status)?;
    if !who.bypass {
        who.may_set_times(&*at.node, given).map_err(fs::status)?;
    }
    at.node.set_times(accessed, modified).map_err(|err| match err {
        radix_vfs::Error::NotSupported => error(Kernel::NotPermitted),
        err => fs::status(err),
    })
}

/// What a file the caller makes through a directory acting for `name`
/// with the permission bits `mode` gets (ADR 0213, 0214): `mode`, and the
/// name's user and group. The VFS takes the caller's file mode mask away
/// from the mode, or masks it with the directory's default access list
/// ([`making`], ADR 0256). A mode past MODE_BITS fails with
/// invalid_argument.
fn made_access(name: &Identity, mode: u32) -> Result<Access> {
    if mode & !directory::MODE_BITS != 0 {
        return Err(error(Kernel::InvalidArgument));
    }
    Ok(Access { owner: name.user, group: name.group, mode: mode as u16 })
}

/// `who`, for a call that makes a node: with the caller's file mode mask,
/// which the VFS applies unless the directory has a default access list
/// (radix_vfs::mount::made_with).
fn making<'a>(user: &UserThread, who: Who<'a>) -> Who<'a> {
    let file_mask = (user.process.posix.lock().file_mask & 0o777) as u16;
    Who { file_mask, ..who }
}

/// `set_access`: changes the owner, group or mode of the node at `at`,
/// each that is KEEP staying. A call that changes no mode is a chown(2),
/// which takes a file's set-user-ID bit away (and its set-group-ID bit
/// if its group may run it) even when its owner and group stay, as
/// Linux does; a new mode is set after that. `who` may make only what
/// [`Who::may_change`] lets it. A filesystem that keeps no owners or modes
/// refuses with not_permitted, as Linux's FAT does. A view's folder's
/// are the directory's under it (ADR 0640). Through a capability with no
/// map, a caller in a map it made below the machine's gives the ids of that
/// map, which are made real before the gate sees them
/// ([`radix_vfs::owners::lower_real`]): invalid_argument for one it holds
/// none for.
#[inline(never)]
fn set_access(
    me: &Caller,
    who: &Who,
    at: &Location,
    owner: u32,
    group: u32,
    mode: u32,
) -> Result<()> {
    let below = at.under();
    let at = below.as_ref().unwrap_or(at);
    let keep = |value: u32| (value != directory::KEEP).then_some(value);
    let (owner, group, mode) = (keep(owner), keep(group), keep(mode));
    if mode.is_some_and(|mode| mode & !directory::MODE_BITS != 0) {
        return Err(error(Kernel::InvalidArgument));
    }
    let node = &at.node;
    let kind = node.kind();
    // lchmod(2): Linux has no mode for a link to change.
    if kind == Kind::Symlink && mode.is_some() {
        return Err(error(Kernel::NotSupported));
    }
    let change = match mode {
        Some(mode) => AccessChange { owner, group, mode: Some(mode as u16), drop_set_ids: false },
        None => AccessChange::chown(kind, owner, group),
    };
    at.writable().map_err(fs::status)?;
    // Through a user map, the change goes in the record (ADR 0632).
    if let Some(inside) = &who.inside {
        return radix_vfs::owners::set_access(who, inside, &**node, change)
            .map_err(refused_as_not_permitted);
    }
    // Through a capability with no map, a caller in a map it made below the
    // machine's names real ids by its own, and the real gate decides.
    let change = match me.machine_map() {
        Some(own) => radix_vfs::owners::lower_real(own, change).map_err(fs::status)?,
        None => change,
    };
    let change = who.may_change(node.access(), change).map_err(fs::status)?;
    node.set_access(&change).map_err(refused_as_not_permitted)?;
    // The access list's entries for the owner, the mask and the others
    // follow the mode (ADR 0256).
    if change.mode.is_some() {
        attributes::mode_changed(&**node, node.access().mode).map_err(fs::status)?;
    }
    Ok(())
}

/// Makes `file`'s changes durable, as its node's filesystem does: FAT,
/// exFAT and ext4 write all their changes, Btrfs a regular file's alone,
/// with its log of fsyncs (ADR 0154).
pub fn sync(file: &FileRef) -> Result<()> {
    file.at.node.sync().map_err(fs::status)
}

/// The ring's read operation: `args` are the offset, address and length.
/// A pipe or a terminal never waits here.
pub fn ring_read(user: &UserThread, cap: u32, args: [u64; 3]) -> Result<[u64; 2]> {
    let (_, file) = objects::file(user.cspace, cap, Rights::READ)?;
    let (address, len) = user_range(UserBuffer { address: args[1], len: args[2] })?;
    Ok([read(user, &file, args[0], address, len, true)?, 0])
}

/// The ring's write operation.
pub fn ring_write(user: &UserThread, cap: u32, args: [u64; 3]) -> Result<[u64; 2]> {
    let (_, file) = objects::file(user.cspace, cap, Rights::WRITE)?;
    let (address, len) = user_range(UserBuffer { address: args[1], len: args[2] })?;
    Ok([write(user, &file, args[0], address, len, true)?, 0])
}

/// The ring's sync operation.
pub fn ring_sync(user: &UserThread, cap: u32) -> Result<[u64; 2]> {
    let (_, file) = objects::file(user.cspace, cap, Rights::NONE)?;
    sync(&file)?;
    Ok([0; 2])
}
