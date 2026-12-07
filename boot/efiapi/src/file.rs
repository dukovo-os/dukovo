// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files on the firmware's file systems: Simple File System and the File
//! Protocol (UEFI 2.10, 13.4 and 13.5), read-only.
//!
//! Files are never opened for writing here. The firmware's FAT driver may
//! change directory entries (times) when a file is written, and it caches
//! what it reads, so the boot manager writes its state files through the
//! partition's own blocks ([`block`](crate::block)) and never through this
//! module (design 3.6.2). A [`Volume`] is the root of one file system, from
//! the handle of a partition (the loaded image's `device_handle`, or one
//! of [`file_systems`]); paths are `\`-separated from its root.

use alloc::vec::Vec;
use core::ptr::{self, NonNull};

use r_efi::protocols::block_io;
use r_efi::protocols::file::{self, MODE_READ};
use r_efi::protocols::simple_file_system;

use crate::firmware::{Handle, check, connect, locate_handles, open_protocol, utf16z};
use crate::pci;
use crate::{Firmware, Result, Status};

/// The most a single `Read` asks of the firmware, which some drivers
/// refuse to read in one piece.
const READ_PIECE: usize = 1 << 20;

/// 64-bit words room for an `EFI_FILE_INFO`: its 80-byte header and a name
/// of the longest FAT length, 255 characters.
const INFO_WORDS: usize = 128;

/// The root of one file system.
pub struct Volume<'fw> {
    root: File<'fw>,
}

/// An open file, closed when dropped.
pub struct File<'fw> {
    firmware: &'fw Firmware,
    protocol: NonNull<file::Protocol>,
}

/// Every handle that offers a file system, once the firmware has started
/// its drivers on every disk.
///
/// A firmware may start them only along the path it booted: the disk
/// controller, the disk and the one partition (OVMF does so when QEMU
/// names its boot devices, and a firmware set to start fast does too), so
/// that the machine's other partitions and disks offer no file system.
/// Every mass storage controller and every disk and partition is connected
/// first, as the firmware's own boot manager does when its first choice
/// fails; network and USB controllers are left as they are.
///
/// # Errors
///
/// The firmware's status.
pub fn file_systems(firmware: &Firmware) -> Result<Vec<Handle>> {
    // The disks are listed once their controllers are connected, which
    // makes them.
    for handle in pci::storage_controllers(firmware).unwrap_or_default() {
        connect(firmware, handle);
    }
    for handle in locate_handles(firmware, &block_io::PROTOCOL_GUID).unwrap_or_default() {
        connect(firmware, handle);
    }
    locate_handles(firmware, &simple_file_system::PROTOCOL_GUID)
}

impl<'fw> Volume<'fw> {
    /// The file system on `handle`.
    ///
    /// # Errors
    ///
    /// `EFI_UNSUPPORTED` when the handle has no file system, or what the
    /// firmware says of the volume: `EFI_VOLUME_CORRUPTED`, `EFI_NO_MEDIA`.
    pub fn open(firmware: &'fw Firmware, handle: Handle) -> Result<Volume<'fw>> {
        let system = open_protocol::<simple_file_system::Protocol>(
            firmware,
            handle,
            &simple_file_system::PROTOCOL_GUID,
        )?;
        let mut root = ptr::null_mut();
        // SAFETY: OpenVolume writes the root directory's protocol into `root`.
        let status = unsafe { (system.as_ref().open_volume)(system.as_ptr(), &raw mut root) };
        check(status)?;
        let protocol = NonNull::new(root).ok_or(Status::NOT_FOUND)?;
        Ok(Volume { root: File { firmware, protocol } })
    }

    /// Opens the file at `path` for reading.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` for a path that names nothing, or what the firmware
    /// says.
    pub fn open_file(&self, path: &str) -> Result<File<'fw>> {
        let name = utf16z(path);
        let mut opened = ptr::null_mut();
        // SAFETY: Open reads the NUL-terminated name and writes the new
        // file's protocol into `opened`; nothing is created in read mode.
        let status = unsafe {
            (self.root.protocol.as_ref().open)(
                self.root.protocol.as_ptr(),
                &raw mut opened,
                name.as_ptr().cast_mut(),
                MODE_READ,
                0,
            )
        };
        check(status)?;
        let protocol = NonNull::new(opened).ok_or(Status::NOT_FOUND)?;
        Ok(File { firmware: self.root.firmware, protocol })
    }
}

impl File<'_> {
    /// The file's size in bytes, from its `EFI_FILE_INFO`.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn size(&self) -> Result<u64> {
        // Eight-byte words give the buffer the alignment the record needs;
        // `file_size` is the second.
        let mut info = [0u64; INFO_WORDS];
        let mut length = size_of_val(&info);
        // SAFETY: GetInfo writes at most `length` bytes into `info`.
        let status = unsafe {
            (self.protocol.as_ref().get_info)(
                self.protocol.as_ptr(),
                ptr::from_ref(&file::INFO_ID).cast_mut(),
                &raw mut length,
                info.as_mut_ptr().cast(),
            )
        };
        check(status)?;
        Ok(info[1])
    }

    /// Reads up to `buffer.len()` bytes from the file's position and
    /// returns how many came; 0 at the end of the file.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let mut length = buffer.len();
        // SAFETY: Read writes at most `length` bytes into the buffer and
        // sets `length` to the number it wrote.
        let status = unsafe {
            (self.protocol.as_ref().read)(
                self.protocol.as_ptr(),
                &raw mut length,
                buffer.as_mut_ptr().cast(),
            )
        };
        check(status)?;
        Ok(length)
    }

    /// The rest of the file in a vector, read in pieces of at most 1 MiB.
    ///
    /// # Errors
    ///
    /// `EFI_OUT_OF_RESOURCES` when the file does not fit in memory, or the
    /// firmware's status.
    pub fn read_to_vec(&mut self) -> Result<Vec<u8>> {
        let size = usize::try_from(self.size()?).map_err(|_| Status::OUT_OF_RESOURCES)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(|_| Status::OUT_OF_RESOURCES)?;
        bytes.resize(size, 0);
        let mut filled = 0;
        while filled < size {
            let end = size.min(filled + READ_PIECE);
            let count = self.read(&mut bytes[filled..end])?;
            if count == 0 {
                break;
            }
            filled += count;
        }
        bytes.truncate(filled);
        Ok(bytes)
    }
}

impl Drop for File<'_> {
    fn drop(&mut self) {
        // A file that cannot be closed stays open until the kernel starts;
        // a drop has no way to say so.
        // SAFETY: the protocol is a file this value opened and closes once.
        let _ = unsafe { (self.protocol.as_ref().close)(self.protocol.as_ptr()) };
    }
}
