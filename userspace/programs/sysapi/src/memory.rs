// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Memory mapped from the kernel, as a benchmark maps it: fresh anonymous
//! pages, whose protection changes while nothing refers to them, and a
//! copy between two buffers with the instruction the kernel's own memory
//! benchmark copies with. These are inlined into a benchmark's loop, so
//! that each costs what its system call or instruction costs, as in C.
//!
//! And memory a program shares with the kernel by a file: a
//! [`MemoryFile`], which has no name, and the one [`SharedMapping`] of
//! its pages, as a picture's memory is shared with the display layer
//! (radix-display(2)). A file a library draws in as well is mapped as
//! [`SharedCells`]. A file another program reads, as windowd reads a
//! window's buffer, is sealed against every other writer before its
//! descriptor goes, and mapped as a [`SealedMapping`]; [`rows`] writes
//! into one without reading each cache line first (ADR 1079).
//!
//! And what a program freed: [`give_back_freed`] leaves none of it with the
//! C library (ADR 1342).

pub mod rows;

use std::cell::Cell;
use std::fs::File;
use std::io::{self, Seek, Write};
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::ptr::NonNull;
#[cfg(not(target_os = "radix"))]
use std::sync::atomic::{AtomicU32, Ordering};

/// What the pages of a [`Mapping`] allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Nothing: a touch faults.
    None,
    /// Reads.
    Read,
    /// Reads and writes.
    ReadWrite,
}

impl Access {
    fn protection(self) -> libc::c_int {
        match self {
            Access::None => libc::PROT_NONE,
            Access::Read => libc::PROT_READ,
            Access::ReadWrite => libc::PROT_READ | libc::PROT_WRITE,
        }
    }
}

/// Fresh anonymous memory of the process's own (mmap(2) with
/// `MAP_PRIVATE | MAP_ANONYMOUS`), unmapped when it is dropped.
///
/// Its bytes are lent only while its pages allow what the loan does, and
/// [`Mapping::protect`] takes it mutably, so no loan outlives a change.
pub struct Mapping {
    at: NonNull<u8>,
    len: usize,
    access: Access,
}

impl Mapping {
    /// `len` bytes of zeroed memory that may be read and written, at an
    /// address the kernel picks, page-aligned.
    ///
    /// # Errors
    ///
    /// EINVAL for a length of 0, and ENOMEM when the process has no room.
    #[inline]
    pub fn anonymous(len: usize) -> io::Result<Mapping> {
        let access = Access::ReadWrite;
        // SAFETY: a private anonymous mapping at an address the kernel
        // picks touches no memory the process has.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                access.protection(),
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let at =
            NonNull::new(at.cast()).ok_or_else(|| io::Error::from_raw_os_error(libc::ENOMEM))?;
        Ok(Mapping { at, len, access })
    }

    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has no bytes, which a mapping never does.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Its bytes, while its pages may be read.
    #[must_use]
    pub fn bytes(&self) -> Option<&[u8]> {
        (self.access != Access::None).then(|| {
            // SAFETY: the mapping is `len` bytes from `at`, readable, and
            // stays so while `self` is borrowed: `protect` and the drop
            // take it mutably or by value.
            unsafe { std::slice::from_raw_parts(self.at.as_ptr(), self.len) }
        })
    }

    /// Its bytes to change, while its pages may be written.
    #[inline]
    pub fn bytes_mut(&mut self) -> Option<&mut [u8]> {
        (self.access == Access::ReadWrite).then(|| {
            // SAFETY: as in `bytes`, and writable; the mutable borrow of
            // `self` is the only loan.
            unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) }
        })
    }

    /// Has its pages allow `access`, as mprotect(2) does.
    ///
    /// # Errors
    ///
    /// ENOMEM when the kernel has no room to split its records of the
    /// process's memory.
    #[inline]
    pub fn protect(&mut self, access: Access) -> io::Result<()> {
        // SAFETY: the range is this mapping's own, page-aligned, and no
        // loan of its bytes is alive while `self` is borrowed mutably.
        crate::checked(unsafe {
            libc::mprotect(self.at.as_ptr().cast(), self.len, access.protection())
        })?;
        self.access = access;
        Ok(())
    }
}

impl Drop for Mapping {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the range is this mapping's own, unmapped once, and no
        // loan of its bytes outlives `self`.
        unsafe { libc::munmap(self.at.as_ptr().cast(), self.len) };
    }
}

/// The kernel's file whose every open makes a memory file with no name
/// (ADR 0851). A sandboxed program has it as every program does, and
/// through it reaches no file but those it made.
#[cfg(target_os = "radix")]
const NEW: &str = "/devices/memory/new";

/// Counts the memory files the process has made on the build machine,
/// for their names.
#[cfg(not(target_os = "radix"))]
static MADE: AtomicU32 = AtomicU32::new(0);

/// How many names [`MemoryFile::new`] tries on the build machine: one
/// that is taken was left by a process of the same number that was
/// killed between making its file and taking the name away.
#[cfg(not(target_os = "radix"))]
const NAMES_TRIED: u32 = 64;

/// A file of memory with no name: pages a program shares with the kernel
/// by the file's slot, as it shares a picture's with the display layer
/// (radix-display(2)), or with another program by handing the file on.
/// It is gone with its last descriptor and mapping.
///
/// The kernel makes the file with no name, and a file that is mapped
/// with [`MemoryFile::map`] gives its descriptor to nothing. So the
/// program reaches its pages only through the one [`SharedMapping`] it
/// may make, and whatever else reaches them was named the file's
/// [`slot`](MemoryFile::slot) in a request of the kernel's. That is why
/// the mapping lends them as slices: see there. A file whose descriptor
/// goes to a library that draws in its pages is not mapped so, but as
/// [`SharedCells`] ([`MemoryFile::map_and_give`]).
#[derive(Debug)]
pub struct MemoryFile {
    file: File,
    /// Whether [`MemoryFile::map`] has mapped it.
    mapped: bool,
}

impl MemoryFile {
    /// A new, empty memory file: the kernel's, with no name, charged to
    /// the program's own domain.
    ///
    /// # Errors
    ///
    /// What open(2) fails with: ENOENT in a view without
    /// `/devices/memory`, EMFILE when the process has too many files
    /// open, ENOMEM when the kernel has no room for another.
    #[cfg(target_os = "radix")]
    pub fn new() -> io::Result<MemoryFile> {
        let file = File::options().read(true).write(true).open(NEW)?;
        Ok(MemoryFile { file, mapped: false })
    }

    /// A new, empty memory file: on a build machine with no memfd, for
    /// the unit tests, a file of its temporary folder (`new_in`).
    ///
    /// # Errors
    ///
    /// What open(2) and unlink(2) fail with: ENOSPC when the folder has
    /// no room for another, EMFILE when the process has too many files
    /// open.
    #[cfg(not(any(target_os = "radix", target_os = "linux")))]
    pub fn new() -> io::Result<MemoryFile> {
        Self::new_in(&std::env::temp_dir())
    }

    /// A new, empty memory file: on a Linux build machine, for the unit
    /// tests, a memfd, which takes seals as the kernel's memory files do.
    ///
    /// # Errors
    ///
    /// What memfd_create(2) fails with: EMFILE when the process has too
    /// many files open, ENOMEM when the kernel has no room for another.
    #[cfg(target_os = "linux")]
    pub fn new() -> io::Result<MemoryFile> {
        use std::os::fd::FromRawFd;
        // SAFETY: the name is a string with its NUL, and the flags are
        // memfd_create's own.
        let fd = unsafe {
            libc::memfd_create(c"memory".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING)
        };
        if fd == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: memfd_create returned a new descriptor, which nothing
        // else owns.
        let file = unsafe { File::from_raw_fd(fd) };
        Ok(MemoryFile { file, mapped: false })
    }

    /// A new, empty memory file made in `folder`, as the build machines
    /// that have no memfd make one: a file under a name nothing else
    /// had, taken away before the file is returned.
    #[cfg(not(target_os = "radix"))]
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "only the tests make one there")
    )]
    fn new_in(folder: &std::path::Path) -> io::Result<MemoryFile> {
        let mut taken = None;
        for _ in 0..NAMES_TRIED {
            let number = MADE.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!("memory-{}-{number}", std::process::id()));
            match File::options().read(true).write(true).create_new(true).open(&path) {
                Ok(file) => {
                    std::fs::remove_file(&path)?;
                    return Ok(MemoryFile { file, mapped: false });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => taken = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(taken.unwrap_or_else(|| io::Error::other("no name for a memory file")))
    }

    /// The slot it is in, which names it in a request of the kernel's
    /// that takes a memory file (MAKE_BUFFER, MAKE_PICTURE). Only a
    /// request that reads its pages is given it once it is mapped.
    #[must_use]
    pub fn slot(&self) -> u32 {
        crate::kernel::slot_of(&self.file)
    }

    /// How many bytes it has.
    ///
    /// # Errors
    ///
    /// What fstat(2) fails with.
    pub fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }

    /// Whether it has no bytes yet.
    ///
    /// # Errors
    ///
    /// What fstat(2) fails with.
    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Gives it `len` bytes: new ones are zero. The display layer sizes
    /// a picture's file itself (MAKE_BUFFER).
    ///
    /// # Errors
    ///
    /// `ErrorKind::InvalidInput` once it is mapped, so that the mapping
    /// keeps the bytes it has; what ftruncate(2) fails with: ENOSPC when
    /// the system has no room.
    pub fn set_len(&mut self, len: u64) -> io::Result<()> {
        if self.mapped {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a memory file keeps its length once it is mapped",
            ));
        }
        self.file.set_len(len)
    }

    /// Maps its first `len` bytes, to read and write. A file is mapped
    /// once: the mapping is the one way the program has to its pages.
    ///
    /// # Errors
    ///
    /// `ErrorKind::InvalidInput` when it was mapped before, when it has
    /// fewer than `len` bytes, so that no byte of the mapping is past
    /// the file's end, or when `len` is 0; what mmap(2) fails with:
    /// ENOMEM when the process has no room.
    pub fn map(&mut self, len: usize) -> io::Result<SharedMapping> {
        if self.mapped || len == 0 || self.len()? < len as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a memory file is mapped once, and for no more bytes than it has",
            ));
        }
        // SAFETY: a new mapping at an address the kernel picks touches no
        // memory the process has; the file is open, and `len` bytes of
        // it are there, as checked above.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                self.file.as_raw_fd(),
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let at =
            NonNull::new(at.cast()).ok_or_else(|| io::Error::from_raw_os_error(libc::ENOMEM))?;
        self.mapped = true;
        Ok(SharedMapping { at, len })
    }

    /// Gives the file's descriptor to a library that maps its pages
    /// itself, as a renderer does the picture it draws in. The library
    /// then answers for what [`SharedMapping`] does here: that nothing
    /// else of the program writes the pages.
    ///
    /// # Errors
    ///
    /// `ErrorKind::InvalidInput` once it is mapped, so that its pages
    /// have one way to them.
    pub fn into_fd(self) -> io::Result<OwnedFd> {
        if self.mapped {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a mapped memory file gives its descriptor to nothing else",
            ));
        }
        Ok(OwnedFd::from(self.file))
    }

    /// A memory file that holds `parts`, one after another, to hand to
    /// another program that reads it from its start. Nobody can change its
    /// bytes or its length, so the one that has it takes no more memory at
    /// this program's cost.
    ///
    /// # Errors
    ///
    /// As [`MemoryFile::new`]; what write(2) fails with, ENOSPC when the
    /// system has no room; what fcntl(2)'s F_ADD_SEALS fails with.
    pub fn sealed_with<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> io::Result<OwnedFd> {
        let mut file = MemoryFile::new()?.file;
        for part in parts {
            file.write_all(part)?;
        }
        file.rewind()?;
        let seals = libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
        seal(&file, seals | libc::F_SEAL_SEAL)?;
        Ok(OwnedFd::from(file))
    }

    /// Maps its first `len` bytes, as [`MemoryFile::map`] does, and
    /// gives its descriptor as well, as [`MemoryFile::into_fd`] does:
    /// for a program that changes what a library drew in the pages
    /// where it lies, as a color filter changes a frame. The pages then
    /// have two ways to them, so this one lends them as cells
    /// ([`SharedCells`]). The library draws on the thread that has it
    /// draw, as a renderer in memory does, and that thread keeps the
    /// mapping.
    ///
    /// # Errors
    ///
    /// As [`MemoryFile::map`].
    pub fn map_and_give(mut self, len: usize) -> io::Result<(SharedCells, OwnedFd)> {
        let mapping = self.map(len)?;
        Ok((SharedCells(mapping), OwnedFd::from(self.file)))
    }

    /// Maps its first `len` bytes, as [`MemoryFile::map`] does, then
    /// seals the file so that nothing can write it but that mapping, nor
    /// change its length, and gives its descriptor: for memory another
    /// program reads, as windowd reads a window's buffer (ADR 1079). The
    /// pages then have one writer, so the mapping lends them as slices
    /// ([`SealedMapping`]).
    ///
    /// The seals are `future_write`, which refuses every write(2) and
    /// every writable mapping made from now on, in any process, while
    /// the one made before it stays writable; `shrink` and `grow`, so
    /// that no page goes from under the slices or is added past them;
    /// and `seal`, so that no seal is added after (radix-memory(7), ADR
    /// 0614). A program that receives the descriptor may only map it to
    /// read.
    ///
    /// # Errors
    ///
    /// As [`MemoryFile::map`]; what fcntl(2)'s F_ADD_SEALS fails with:
    /// EINVAL for a file that takes no seals.
    pub fn seal_and_give(mut self, len: usize) -> io::Result<(SealedMapping, OwnedFd)> {
        let mapping = self.map(len)?;
        let seals = SEAL_FUTURE_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        seal(&self.file, seals)?;
        Ok((SealedMapping(mapping), OwnedFd::from(self.file)))
    }
}

/// Adds `seals` to `file`, which nobody can take off again.
fn seal(file: &File, seals: libc::c_int) -> io::Result<()> {
    // SAFETY: F_ADD_SEALS reads its third argument as an int and touches no
    // memory of the process; the descriptor is open while it is borrowed.
    crate::checked(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) })?;
    Ok(())
}

/// The seal that refuses every way to write a file's pages made after
/// it: Linux's `F_SEAL_FUTURE_WRITE`, by the bit Radix takes for it too
/// (`kernel/lib/linux/src/memfd.rs`). The C library's table of seals
/// passes it on, though its header has no name for it.
const SEAL_FUTURE_WRITE: libc::c_int = 0x10;

/// Whether `file` is a memory file that is sealed against another length
/// and against writes, as one is that [`MemoryFile::seal_and_give`] gave: a
/// program that is handed it can count on its length, and its bytes change
/// only through a mapping that was made before the seals. A file of another
/// kind takes no seals and is not.
#[must_use]
pub fn is_sealed(file: BorrowedFd<'_>) -> bool {
    // SAFETY: F_GET_SEALS takes no third argument and touches no memory of
    // the process; the descriptor is open while it is borrowed.
    let seals = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
    let length = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
    // -1, which a file without seals fails with, has every bit.
    seals != -1 && seals & length == length && seals & (libc::F_SEAL_WRITE | SEAL_FUTURE_WRITE) != 0
}

/// The pages of a [`MemoryFile`], mapped to read and write and unmapped
/// when it is dropped. What is written is in the file at once, for
/// whatever else shows or reads it.
///
/// Its bytes are lent as slices because nothing else writes them. The
/// program has no other way to them: the file gives out no descriptor,
/// is mapped once, and keeps its length from then on. And the rule for
/// the whole program is that a kernel request it names the file's slot
/// in only reads the pages, as the display layer reads a picture's.
#[derive(Debug)]
pub struct SharedMapping {
    at: NonNull<u8>,
    len: usize,
}

impl SharedMapping {
    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has no bytes, which a mapping never does.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is `len` bytes from `at`, readable, inside
        // the file as `map` checked and `set_len` keeps, and stays
        // mapped while `self` is borrowed; nothing writes the pages but
        // this process (the type's rule), and it only through
        // `bytes_mut`, which borrows `self` mutably.
        unsafe { std::slice::from_raw_parts(self.at.as_ptr(), self.len) }
    }

    /// Its bytes to change.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `bytes`, and writable; the mutable borrow of
        // `self` is the only loan of the pages in this process, which
        // has no other mapping of the file and no descriptor of it.
        unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) }
    }
}

impl Drop for SharedMapping {
    fn drop(&mut self) {
        // SAFETY: the range is this mapping's own, unmapped once, and no
        // loan of its bytes outlives `self`.
        unsafe { libc::munmap(self.at.as_ptr().cast(), self.len) };
    }
}

/// The pages of a [`MemoryFile`] that a library draws in through the
/// file's descriptor ([`MemoryFile::map_and_give`]), mapped to read and
/// write and unmapped when it is dropped.
///
/// Its bytes are lent as cells, because they have another way to them:
/// a cell says of its byte only that it is one, whatever the library
/// wrote there since the program last read it. A loan of slices, as a
/// [`SharedMapping`] gives, would say that nothing else writes them. The
/// type is on one thread for good, and so are its loans.
#[derive(Debug)]
pub struct SharedCells(
    /// The mapping, of which this type uses the address, the length and
    /// the unmapping, and none of its loans.
    SharedMapping,
);

impl SharedCells {
    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len
    }

    /// Whether it has no bytes, which a mapping never does.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.len == 0
    }

    /// Its bytes, to read and to change.
    #[must_use]
    pub fn cells(&self) -> &[Cell<u8>] {
        // SAFETY: the mapping is `len` bytes from `at`, readable and
        // writable, inside the file as `map` checked, and stays mapped
        // while `self` is borrowed. A `Cell<u8>` is laid out as a `u8`,
        // and every byte is one. A cell may be written while it is lent,
        // which is all that the loans of this mapping and the library's
        // own mapping of the pages do to each other: both are on the
        // thread that holds `self`, which goes to no other
        // (`map_and_give`).
        unsafe { std::slice::from_raw_parts(self.0.at.as_ptr().cast::<Cell<u8>>(), self.0.len) }
    }
}

/// The pages of a [`MemoryFile`] sealed and given to another program
/// ([`MemoryFile::seal_and_give`]), mapped to read and write and unmapped
/// when it is dropped.
///
/// Its bytes are lent as slices because nothing else can write them:
/// the seals refuse every write(2) and every writable mapping made after
/// this one, whoever holds the descriptor, and every change of the
/// file's length. Whoever reads the pages sees what is written at once.
/// It may go to another thread, as a window's buffers go to the thread
/// that draws them.
#[derive(Debug)]
pub struct SealedMapping(
    /// The mapping, of which this type uses the address, the length and
    /// the unmapping, and none of its loans.
    SharedMapping,
);

// SAFETY: the mapping is the process's own memory, which any of its
// threads may reach, and the type holds no loan of it; its loans follow
// Rust's rules, as a `Vec<u8>`'s do.
unsafe impl Send for SealedMapping {}

// SAFETY: as for `Send`; a shared borrow lends only `&[u8]`, and the
// seals keep every other writer off the pages.
unsafe impl Sync for SealedMapping {}

impl SealedMapping {
    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len
    }

    /// Whether it has no bytes, which a mapping never does.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.len == 0
    }

    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is `len` bytes from `at`, readable, inside
        // the file as `map` checked and the shrink seal keeps, and stays
        // mapped while `self` is borrowed. The future_write seal leaves
        // this mapping the only writer of the pages, and it writes only
        // through `bytes_mut`, which borrows `self` mutably.
        unsafe { std::slice::from_raw_parts(self.0.at.as_ptr(), self.0.len) }
    }

    /// Its bytes to change.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `bytes`, and writable, as the mapping was made
        // before the seal; the mutable borrow of `self` is the only loan
        // of the pages, which nothing else can write.
        unsafe { std::slice::from_raw_parts_mut(self.0.at.as_ptr(), self.0.len) }
    }
}

// SAFETY: this is the C library's function as malloc.h declares it, in glibc
// and in mlibc alike. It may be called on any thread at any time.
unsafe extern "C" {
    safe fn malloc_trim(pad: usize) -> libc::c_int;
}

/// Gives the system the memory that the C library keeps of what was freed,
/// for the next that is asked for. For a program that did much and comes to
/// rest, as a service does between two requests: what it takes next costs a
/// page fault for each page again.
pub fn give_back_freed() {
    let _ = malloc_trim(0);
}

/// Copies `from` into `to` with `rep movsb`, as the kernel's memory
/// benchmark copies, so that the two measure the same instruction.
///
/// # Panics
///
/// When the two are not the same length.
#[cfg(target_arch = "x86_64")]
#[inline]
pub fn copy_bytes(to: &mut [u8], from: &[u8]) {
    assert_eq!(to.len(), from.len(), "a copy between buffers of different lengths");
    // SAFETY: rep movsb copies rcx bytes from rsi to rdi, upwards, as the
    // ABI leaves the direction flag clear; both slices are that long,
    // `to` may be written, and a mutable and a shared borrow never
    // overlap.
    unsafe {
        std::arch::asm!(
            "rep movsb",
            inout("rsi") from.as_ptr() => _,
            inout("rdi") to.as_mut_ptr() => _,
            inout("rcx") from.len() => _,
            options(nostack, preserves_flags),
        );
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use std::os::fd::AsFd;

    use super::*;

    #[test]
    fn a_mapping_is_zeroed_and_lends_only_what_its_pages_allow() {
        let mut mapping = Mapping::anonymous(8192).unwrap();
        assert_eq!(mapping.len(), 8192);
        assert!(mapping.bytes().unwrap().iter().all(|&b| b == 0));
        mapping.bytes_mut().unwrap()[4097] = 7;
        mapping.protect(Access::Read).unwrap();
        assert!(mapping.bytes_mut().is_none());
        assert_eq!(mapping.bytes().unwrap()[4097], 7);
        mapping.protect(Access::None).unwrap();
        assert!(mapping.bytes().is_none());
        mapping.protect(Access::ReadWrite).unwrap();
        assert_eq!(mapping.bytes_mut().unwrap()[4097], 7);
        assert!(Mapping::anonymous(0).is_err());
    }

    /// The memory of this process's own, in KiB, that holds what was written.
    fn written() -> u64 {
        let all = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap();
        let line = all.lines().find_map(|line| line.strip_prefix("Anonymous:")).unwrap();
        line.trim().trim_end_matches(" kB").parse().unwrap()
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn memory_that_was_freed_goes_back_once_that_is_asked_for() {
        // Blocks of 32 KiB are cut from the heap: each is held there by the
        // small one after it.
        let blocks: Vec<_> = (0..2_000).map(|_| (vec![1_u8; 32 << 10], Box::new(1_u8))).collect();
        let all = written();
        let held: Vec<_> = blocks.into_iter().map(|(_, small)| small).collect();
        give_back_freed();
        let left = written();
        assert!(left + (40 << 10) < all, "{left} KiB of {all} KiB are left");
        drop(held);
    }

    #[test]
    fn a_memory_file_is_mapped_once_within_its_length_and_has_no_name() {
        let mut file = MemoryFile::new().unwrap();
        assert!(file.is_empty().unwrap());
        assert!(file.map(4096).is_err(), "no mapping past the file's end");
        file.set_len(8192).unwrap();
        assert!(file.map(0).is_err());
        assert!(file.map(8193).is_err());
        let mut mapping = file.map(8192).unwrap();
        assert_eq!((mapping.len(), mapping.is_empty()), (8192, false));
        assert!(mapping.bytes().iter().all(|&byte| byte == 0));
        mapping.bytes_mut()[5000] = 9;
        assert_eq!(mapping.bytes()[5000], 9);
        // The pages are the file's: what reads the file reads them.
        let mut read = [0u8; 1];
        std::os::unix::fs::FileExt::read_exact_at(&file.file, &mut read, 5000).unwrap();
        assert_eq!(read, [9]);
        // The mapping is the one way to them, and they stay under it.
        assert!(file.map(4096).is_err(), "a second mapping");
        assert!(file.set_len(4096).is_err(), "a mapped file made shorter");
        assert_eq!(file.len().unwrap(), 8192);
        // The mapping outlives the file's descriptor.
        drop(file);
        assert_eq!(mapping.bytes()[5000], 9);
    }

    #[cfg(not(target_os = "radix"))]
    #[test]
    fn a_memory_file_made_in_a_folder_leaves_no_name_there() {
        // Each file is another, and none is left in the folder it was made
        // in: a folder of the test's own, as the other tests make memory
        // files in the temporary folder while it runs.
        let folder = std::env::temp_dir().join(format!("memory-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let second = MemoryFile::new_in(&folder).unwrap();
        assert!(second.is_empty().unwrap());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn a_file_a_library_draws_in_is_mapped_as_cells_that_hold_what_it_draws() {
        use std::os::unix::fs::FileExt;
        let mut file = MemoryFile::new().unwrap();
        file.set_len(8192).unwrap();
        let (mapping, descriptor) = file.map_and_give(8192).unwrap();
        assert_eq!((mapping.len(), mapping.is_empty()), (8192, false));
        let cells = mapping.cells();
        assert!(cells.iter().all(|cell| cell.get() == 0));
        // What goes in by the other way is in a cell that is lent.
        let other = File::from(descriptor);
        other.write_all_at(&[7], 5000).unwrap();
        assert_eq!(cells[5000].get(), 7);
        // And what a cell is set to is in the file.
        cells[5001].set(9);
        let mut read = [0u8; 2];
        other.read_exact_at(&mut read, 5000).unwrap();
        assert_eq!(read, [7, 9]);
        // The mapping outlives the descriptor.
        drop(other);
        assert_eq!(mapping.cells()[5001].get(), 9);
        // A file is mapped once, this way or the other, and within its
        // length.
        let mut mapped = MemoryFile::new().unwrap();
        mapped.set_len(4096).unwrap();
        let _mapping = mapped.map(4096).unwrap();
        assert!(mapped.map_and_give(4096).is_err(), "a second mapping");
        assert!(MemoryFile::new().unwrap().map_and_give(4096).is_err(), "past the file's end");
    }

    /// Maps all of `file` shared with `protection`, as another program
    /// that holds its descriptor would.
    #[cfg(target_os = "linux")]
    fn map_shared(file: &File, protection: libc::c_int) -> io::Result<NonNull<u8>> {
        let len = usize::try_from(file.metadata()?.len()).unwrap();
        // SAFETY: a new mapping at an address the kernel picks touches no
        // memory of the process; the test unmaps it.
        let at = unsafe {
            libc::mmap(std::ptr::null_mut(), len, protection, libc::MAP_SHARED, file.as_raw_fd(), 0)
        };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(NonNull::new(at.cast()).unwrap())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_is_sealed_once_neither_its_length_nor_its_bytes_can_change() {
        let sealed_with = |seals: libc::c_int| {
            let mut memory = MemoryFile::new().unwrap();
            memory.set_len(4096).unwrap();
            // SAFETY: F_ADD_SEALS reads its third argument as an int and
            // touches no memory of the process.
            let added = unsafe { libc::fcntl(memory.file.as_raw_fd(), libc::F_ADD_SEALS, seals) };
            assert_eq!(added, 0);
            is_sealed(memory.file.as_fd())
        };
        let length = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
        for (seals, sealed) in [
            (0, false),
            (length, false),
            (libc::F_SEAL_WRITE | libc::F_SEAL_GROW, false),
            (libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK, false),
            (libc::F_SEAL_WRITE | length, true),
            (SEAL_FUTURE_WRITE | length, true),
        ] {
            assert_eq!(sealed_with(seals), sealed, "{seals:#x}");
        }
        let (reads, _writes) = io::pipe().unwrap();
        assert!(!is_sealed(reads.as_fd()), "a pipe takes no seals");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_sealed_with_its_text_is_read_and_never_changed() {
        use std::io::Read;
        let mut file = File::from(MemoryFile::sealed_with([&b"ab"[..], b"", b"c"]).unwrap());
        let refused = |result: io::Result<()>| result.unwrap_err().raw_os_error();
        assert_eq!(refused(file.set_len(1 << 30)), Some(libc::EPERM));
        assert_eq!(refused(file.set_len(0)), Some(libc::EPERM));
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!(text, "abc");
        assert_eq!(refused(file.write_all(b"d")), Some(libc::EPERM));
        assert!(is_sealed(file.as_fd()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_sealed_file_is_written_through_its_own_mapping_alone() {
        use std::os::unix::fs::FileExt;
        const LEN: usize = 8192;
        let mut file = MemoryFile::new().unwrap();
        file.set_len(LEN as u64).unwrap();
        let (mut mapping, descriptor) = file.seal_and_give(LEN).unwrap();
        assert_eq!((mapping.len(), mapping.is_empty()), (LEN, false));
        mapping.bytes_mut()[5000] = 9;
        assert_eq!(mapping.bytes()[5000], 9);
        let other = File::from(descriptor);
        let mut read = [0u8; 1];
        other.read_exact_at(&mut read, 5000).unwrap();
        assert_eq!(read, [9], "the reader sees what the mapping wrote");

        // The holder of the descriptor writes nothing, and changes no
        // length.
        let refused = |result: io::Result<()>| result.unwrap_err().raw_os_error();
        assert_eq!(refused(other.write_all_at(&[1], 0)), Some(libc::EPERM));
        assert_eq!(refused(other.set_len(LEN as u64 / 2)), Some(libc::EPERM));
        assert_eq!(refused(other.set_len(LEN as u64 * 2)), Some(libc::EPERM));
        let writable = map_shared(&other, libc::PROT_READ | libc::PROT_WRITE).map(drop);
        assert_eq!(refused(writable), Some(libc::EPERM));
        // SAFETY: F_GET_SEALS takes no third argument and touches no
        // memory of the process.
        let seals = unsafe { libc::fcntl(other.as_raw_fd(), libc::F_GET_SEALS) };
        let all = SEAL_FUTURE_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        assert_eq!(seals, all);
        assert!(is_sealed(other.as_fd()));

        // It maps the pages to read, and can never make that writable.
        let at = map_shared(&other, libc::PROT_READ).unwrap();
        // SAFETY: the mapping is LEN bytes from `at`, readable.
        assert_eq!(unsafe { *at.as_ptr().add(5000) }, 9);
        mapping.bytes_mut()[5001] = 7;
        // SAFETY: as above; the same pages, so the new byte shows.
        assert_eq!(unsafe { *at.as_ptr().add(5001) }, 7);
        // SAFETY: the range is the test's own mapping.
        let made_writable =
            unsafe { libc::mprotect(at.as_ptr().cast(), LEN, libc::PROT_READ | libc::PROT_WRITE) };
        assert_eq!(made_writable, -1);
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::EACCES));
        // SAFETY: the test's own mapping, unmapped once.
        unsafe { libc::munmap(at.as_ptr().cast(), LEN) };

        // A file mapped before is not sealed and given.
        let mut mapped = MemoryFile::new().unwrap();
        mapped.set_len(4096).unwrap();
        let _mapping = mapped.map(4096).unwrap();
        assert!(mapped.seal_and_give(4096).is_err());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_copy_copies_every_byte() {
        let from: Vec<u8> = (0..=255).cycle().take(5000).collect();
        let mut to = vec![0u8; 5000];
        copy_bytes(&mut to, &from);
        assert_eq!(to, from);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    #[should_panic(expected = "different lengths")]
    fn a_copy_between_lengths_is_refused() {
        copy_bytes(&mut [0u8; 2], &[1u8; 3]);
    }
}
