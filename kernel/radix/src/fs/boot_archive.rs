// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot archive: where it is in memory, its `system` directory as a
//! filesystem, and the end of it.
//!
//! The boot loader loads it, and everything read from it is read where it
//! put it (ADR 0392). A system that runs from a disk mounts the archive at
//! most to ask for the disk's passphrase, so once the disk is `/system`
//! Spark gives its memory back (`release_boot_archive`, radix-platform(2),
//! ADR 0978): a few MiB that an idle machine would otherwise never use
//! again.

use radix_abi::errors::{File, Kernel};
use radix_hal::BootModule;
use radix_mm::{FRAMES, PAGE_SIZE};
use radix_sync::Mutex;
use radix_vfs::bootfs::BootFs;
use radix_vfs::{
    Error, FileSystem, FsInfo, FsKind, FsRef, KArc, Node, NodeRef, Result, Wanted, mem,
};

/// The archive, while it is in memory.
struct Archive {
    bytes: &'static [u8],
    /// The physical address of its bytes.
    start: u64,
    /// The filesystem made of it when it was first mounted: each mount is
    /// of the same files.
    mounted: Option<KArc<BootFs>>,
}

/// Locked for as long as its bytes are read other than through its
/// filesystem.
static ARCHIVE: Mutex<Option<Archive>> = Mutex::new(None);

/// Takes `module`, which the boot loader loaded, as the boot archive.
pub fn set(module: &BootModule) {
    *ARCHIVE.lock() = Some(Archive { bytes: module.bytes, start: module.start, mounted: None });
}

/// Whether there is a boot archive.
pub fn is_loaded() -> bool {
    ARCHIVE.lock().is_some()
}

/// Calls `f` with the archive's bytes, which stay until it returns: `None`
/// without an archive.
pub fn with_bytes<R>(f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    ARCHIVE.lock().as_ref().map(|archive| f(archive.bytes))
}

/// The boot archive's `system` directory as a filesystem, for `/system`:
/// the archive's paths start with `system/`, as the kernel and Spark name
/// programs in it.
pub fn system() -> Result<FsRef> {
    let mut archive = ARCHIVE.lock();
    let archive = archive.as_mut().ok_or(Error::NotFound)?;
    let whole = match &archive.mounted {
        Some(whole) => whole.clone(),
        None => {
            let whole = BootFs::new(archive.bytes, unpack_piece)?;
            archive.mounted.insert(whole).clone()
        }
    };
    let root = whole.root().lookup("system")?;
    super::fs_ref(mem::arc(Subtree { inner: super::fs_ref(whole)?, root })?)
}

/// Why the archive's memory was not given back.
#[derive(Clone, Copy, Debug)]
pub enum NotReleased {
    /// There is no archive, or not any more.
    NoArchive,
    /// It is mounted, or a file in it is open or runs as a program.
    InUse,
}

impl NotReleased {
    /// The status `release_boot_archive` fails with.
    pub fn status(self) -> radix_abi::Status {
        match self {
            NotReleased::NoArchive => File::NotFound.status(0),
            NotReleased::InUse => Kernel::Busy.status(0),
        }
    }
}

/// Ends the archive and gives its memory to the frame allocator. Returns
/// how many bytes that was: whole pages only.
pub fn release() -> core::result::Result<u64, NotReleased> {
    let mut slot = ARCHIVE.lock();
    let Some(archive) = slot.as_ref() else { return Err(NotReleased::NoArchive) };
    if archive.mounted.as_ref().is_some_and(|whole| !BootFs::is_unused(whole)) {
        return Err(NotReleased::InUse);
    }
    let Some(Archive { bytes, start, mounted }) = slot.take() else {
        return Err(NotReleased::NoArchive);
    };
    // Nothing has the filesystem or a file of it, and with the lock held
    // nothing gets one, so this is the end of both. If it were not, what
    // somebody still reads would stay in memory for good.
    if !mounted.is_none_or(BootFs::end) {
        radix_klog::warn!("Boot archive: a file of it is in use, so its memory stays taken");
        return Ok(0);
    }
    // From here on nothing reads its bytes: the filesystem had the one
    // copy of the reference to them that outlived the boot.
    let frames = FRAMES.release(start, start + bytes.len() as u64);
    Ok(frames * PAGE_SIZE as u64)
}

/// Unpacks a piece of one of the boot archive's packed files (ADR 0939),
/// with Btrfs's decoder.
fn unpack_piece(frame: &[u8], out: &mut [u8]) -> radix_vfs::Result<()> {
    let made = radix_btrfs::zstd::Zstd::new()?.decompress(frame, out)?;
    if made == out.len() { Ok(()) } else { Err(Error::Corrupt) }
}

/// A directory of a filesystem as a filesystem of its own.
struct Subtree {
    inner: FsRef,
    root: NodeRef,
}

impl FileSystem for Subtree {
    fn kind(&self) -> FsKind {
        self.inner.kind()
    }

    fn root(&self) -> NodeRef {
        self.root.clone()
    }

    fn info(&self) -> FsInfo {
        self.inner.info()
    }

    fn info_at(&self, node: &dyn Node) -> FsInfo {
        self.inner.info_at(node)
    }

    fn read_only(&self) -> bool {
        self.inner.read_only()
    }

    fn sync(&self) -> radix_vfs::Result<()> {
        self.inner.sync()
    }

    fn is_dirty(&self) -> bool {
        self.inner.is_dirty()
    }

    fn is_syncing(&self) -> bool {
        self.inner.is_syncing()
    }

    fn is_due(&self) -> bool {
        self.inner.is_due()
    }

    fn shrink(&self, wanted: &mut Wanted) {
        self.inner.shrink(wanted);
    }

    fn light_drops(&self) -> bool {
        self.inner.light_drops()
    }
}
