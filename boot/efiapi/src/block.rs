// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A disk's or partition's blocks: the Block I/O protocol (UEFI 2.10,
//! 13.9).
//!
//! The boot manager reads and writes its state files here, in the blocks
//! the file's data lies in (found by `fatmap`), as GRUB's `save_env` does,
//! and reads the trial's block back after writing it. A media marked
//! read-only, or a write that fails, is a write that did not happen
//! (design 3.6.2).

use core::marker::PhantomData;
use core::ptr::{self, NonNull};

use r_efi::protocols::block_io::{self, Protocol};

use crate::devpath::DevicePath;
use crate::firmware::{Handle, boot, check, open_protocol};
use crate::{Firmware, Result, Status};

/// The blocks of a device.
pub struct BlockDevice<'fw> {
    protocol: NonNull<Protocol>,
    firmware: PhantomData<&'fw Firmware>,
}

/// What the device says of its media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Media {
    /// The media's id, which every read and write names; it changes when
    /// the media does.
    pub media_id: u32,
    /// The size of a block in bytes.
    pub block_size: u32,
    /// The address of the last block, so the device has `last_block + 1`.
    pub last_block: u64,
    /// Whether writes are refused.
    pub read_only: bool,
    /// The alignment a buffer's address needs, in bytes; 0 or 1 for none.
    pub io_align: u32,
}

impl<'fw> BlockDevice<'fw> {
    /// The blocks of the device `handle` names. A partition handle offers
    /// them itself; where a handle does not, the device with the same
    /// device path is the one.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` when no device with that path offers blocks, or what
    /// the firmware says.
    pub fn open(firmware: &'fw Firmware, handle: Handle) -> Result<BlockDevice<'fw>> {
        let protocol = match open_protocol(firmware, handle, &block_io::PROTOCOL_GUID) {
            Ok(protocol) => protocol,
            Err(Status::NOT_FOUND | Status::UNSUPPORTED) => same_path(firmware, handle)?,
            Err(status) => return Err(status),
        };
        Ok(BlockDevice { protocol, firmware: PhantomData })
    }

    /// What the device says of its media now.
    pub fn media(&self) -> Media {
        // SAFETY: the protocol's media record is valid while boot services run.
        let media = unsafe { &*self.protocol.as_ref().media };
        Media {
            media_id: media.media_id,
            block_size: media.block_size,
            last_block: media.last_block,
            read_only: media.read_only,
            io_align: media.io_align,
        }
    }

    /// Reads `buffer.len() / block_size` blocks from block `lba`. The
    /// buffer's length is a whole number of blocks and its address meets
    /// [`Media::io_align`], or the device answers `EFI_BAD_BUFFER_SIZE` or
    /// `EFI_INVALID_PARAMETER`.
    ///
    /// # Errors
    ///
    /// The device's status: `EFI_DEVICE_ERROR`, `EFI_NO_MEDIA`,
    /// `EFI_MEDIA_CHANGED`.
    pub fn read_blocks(&self, lba: u64, buffer: &mut [u8]) -> Result<()> {
        let media_id = self.media().media_id;
        // SAFETY: ReadBlocks writes at most `buffer.len()` bytes into the buffer.
        let status = unsafe {
            (self.protocol.as_ref().read_blocks)(
                self.protocol.as_ptr(),
                media_id,
                lba,
                buffer.len(),
                buffer.as_mut_ptr().cast(),
            )
        };
        check(status)
    }

    /// Writes `buffer.len() / block_size` blocks from block `lba`, with
    /// the same rules for the buffer as [`BlockDevice::read_blocks`]. The
    /// blocks may sit in the device's cache until [`BlockDevice::flush_blocks`].
    ///
    /// # Errors
    ///
    /// The device's status: `EFI_WRITE_PROTECTED` for read-only media,
    /// `EFI_DEVICE_ERROR`, `EFI_NO_MEDIA`, `EFI_MEDIA_CHANGED`.
    pub fn write_blocks(&self, lba: u64, buffer: &[u8]) -> Result<()> {
        let media_id = self.media().media_id;
        // SAFETY: WriteBlocks reads at most `buffer.len()` bytes from the
        // buffer and does not write to it.
        let status = unsafe {
            (self.protocol.as_ref().write_blocks)(
                self.protocol.as_ptr(),
                media_id,
                lba,
                buffer.len(),
                buffer.as_ptr().cast_mut().cast(),
            )
        };
        check(status)
    }

    /// Writes what the device holds in its cache to the media.
    ///
    /// # Errors
    ///
    /// The device's status.
    pub fn flush_blocks(&self) -> Result<()> {
        // SAFETY: FlushBlocks takes the protocol and nothing else.
        let status = unsafe { (self.protocol.as_ref().flush_blocks)(self.protocol.as_ptr()) };
        check(status)
    }
}

/// The Block I/O of the device whose device path is `handle`'s, which is
/// not on `handle` itself: `LocateDevicePath` finds the handle that matches
/// as much of the path as it can, and it is the one only when nothing of
/// the path is left over.
fn same_path(firmware: &Firmware, handle: Handle) -> Result<NonNull<Protocol>> {
    let path = DevicePath::of_handle(firmware, handle)?;
    let mut remaining = path.as_raw();
    let mut device = ptr::null_mut();
    // SAFETY: LocateDevicePath reads the path, moves `remaining` along it
    // to the nodes it did not match and writes the handle it found.
    let status = unsafe {
        (boot(firmware).locate_device_path)(
            ptr::from_ref(&block_io::PROTOCOL_GUID).cast_mut(),
            &raw mut remaining,
            &raw mut device,
        )
    };
    check(status)?;
    if !path.ends_at(path.offset_of(remaining.cast_const())) {
        return Err(Status::NOT_FOUND);
    }
    let device = Handle::from_raw(device).ok_or(Status::NOT_FOUND)?;
    open_protocol(firmware, device, &block_io::PROTOCOL_GUID)
}
