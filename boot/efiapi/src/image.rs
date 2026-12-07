// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images: the Loaded Image protocol and the boot services that load,
//! start and leave one (UEFI 2.10, 9.1 and 7.4).
//!
//! The boot manager loads a startup image from its file's device path,
//! gives the child its request as load options and starts it, as GRUB's
//! `chainloader` does; the stub reads its own image and its request, and
//! leaves with [`exit`] and a reason when it cannot start the kernel.

use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{self, NonNull};
use core::slice;

use r_efi::protocols::loaded_image;

use crate::devpath::DevicePath;
use crate::firmware::{Handle, boot, check, free_pool, image_handle, open_protocol};
use crate::{Firmware, Result, Status};

/// What the firmware knows of a loaded image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedImage {
    /// Where the image's first byte is in memory.
    pub image_base: u64,
    /// The image's size in memory.
    pub image_size: u64,
    /// The device the image was loaded from; none for an image loaded from
    /// a buffer.
    pub device_handle: Option<Handle>,
    /// The image's path on that device; none for an image loaded from a
    /// buffer.
    pub file_path: Option<DevicePath>,
    /// The bytes the image was started with (a request, for the stub).
    pub load_options: Vec<u8>,
}

/// An image loaded and not started yet. It is unloaded when dropped,
/// unless [`Child::start`] ran it.
pub struct Child<'fw> {
    firmware: &'fw Firmware,
    handle: Handle,
    load_options: Vec<u8>,
    loaded: bool,
}

/// How a started image ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    /// The status the image returned or exited with. A failure of
    /// `StartImage` itself (an image that is not an application) shows
    /// here too.
    pub status: Status,
    /// The reason the image gave, from its exit data; empty when it gave
    /// none.
    pub message: String,
}

/// What the firmware knows of the image `handle`.
///
/// # Errors
///
/// `EFI_UNSUPPORTED` for a handle that is not an image, or the firmware's
/// status.
pub fn loaded_image(firmware: &Firmware, handle: Handle) -> Result<LoadedImage> {
    let image = protocol(firmware, handle)?;
    // SAFETY: the protocol interface is valid while boot services run.
    let image = unsafe { image.as_ref() };
    let file_path = if image.file_path.is_null() {
        None
    } else {
        // SAFETY: a loaded image's file path is an end-terminated device
        // path the firmware keeps while the image is loaded.
        Some(unsafe { DevicePath::from_raw(image.file_path)? })
    };
    let load_options = if image.load_options.is_null() {
        Vec::new()
    } else {
        // SAFETY: `load_options` points to `load_options_size` bytes the
        // image was started with.
        let bytes = unsafe {
            slice::from_raw_parts(
                image.load_options.cast::<u8>(),
                usize::try_from(image.load_options_size).map_err(|_| Status::INVALID_PARAMETER)?,
            )
        };
        bytes.to_vec()
    };
    Ok(LoadedImage {
        image_base: image.image_base.addr() as u64,
        image_size: image.image_size,
        device_handle: Handle::from_raw(image.device_handle),
        file_path,
        load_options,
    })
}

/// What the firmware knows of the running image.
///
/// # Errors
///
/// As [`loaded_image()`].
pub fn own(firmware: &Firmware) -> Result<LoadedImage> {
    loaded_image(firmware, image_handle())
}

/// The running image's bytes as they lie in memory, headers first, for the
/// stub to read its own sections.
///
/// # Errors
///
/// As [`loaded_image()`].
pub fn own_bytes(firmware: &Firmware) -> Result<&[u8]> {
    let image = protocol(firmware, image_handle())?;
    // SAFETY: the protocol interface is valid while boot services run.
    let image = unsafe { image.as_ref() };
    let size = usize::try_from(image.image_size).map_err(|_| Status::INVALID_PARAMETER)?;
    // SAFETY: the firmware keeps the running image's `image_size` bytes at
    // `image_base`, readable, until the image ends.
    Ok(unsafe { slice::from_raw_parts(image.image_base.cast::<u8>(), size) })
}

/// The loaded image protocol of `handle`.
fn protocol(firmware: &Firmware, handle: Handle) -> Result<NonNull<loaded_image::Protocol>> {
    open_protocol(firmware, handle, &loaded_image::PROTOCOL_GUID)
}

/// Loads the image at `path`, a device path that names its device and its
/// file, but does not start it.
///
/// # Errors
///
/// The firmware's status: `EFI_NOT_FOUND` for a file that is not there,
/// `EFI_SECURITY_VIOLATION` or `EFI_ACCESS_DENIED` for one the firmware's
/// policy refuses, `EFI_UNSUPPORTED` for a file that is not an image.
pub fn load_image<'fw>(firmware: &'fw Firmware, path: &DevicePath) -> Result<Child<'fw>> {
    let mut handle = ptr::null_mut();
    // SAFETY: LoadImage reads the path, loads the file it names and writes
    // the new image's handle; the boot policy is off, as for a file path.
    let status = unsafe {
        (boot(firmware).load_image)(
            false.into(),
            image_handle().as_raw(),
            path.as_raw(),
            ptr::null_mut(),
            0,
            &raw mut handle,
        )
    };
    let child = Handle::from_raw(handle);
    if status == Status::SECURITY_VIOLATION {
        // The firmware loaded the image and then refused to let it run; the
        // handle is the caller's to unload (UEFI 2.10, 7.4.1).
        if let Some(handle) = child {
            unload(firmware, handle);
        }
        return Err(status);
    }
    check(status)?;
    let handle = child.ok_or(Status::NOT_FOUND)?;
    Ok(Child { firmware, handle, load_options: Vec::new(), loaded: true })
}

/// Unloads an image that was loaded and will not run.
fn unload(firmware: &Firmware, handle: Handle) {
    // An image that cannot be unloaded stays in memory until the kernel
    // starts; the caller has a failure of its own to report.
    // SAFETY: the handle is an image that was loaded and is not started.
    let _ = unsafe { (boot(firmware).unload_image)(handle.as_raw()) };
}

impl Child<'_> {
    /// Sets the bytes the child is started with, which it reads as its
    /// load options. They are copied, and kept until the child ends.
    ///
    /// # Errors
    ///
    /// `EFI_INVALID_PARAMETER` for more bytes than a 32-bit size holds, or
    /// the firmware's status.
    pub fn set_load_options(&mut self, options: &[u8]) -> Result<()> {
        let size = u32::try_from(options.len()).map_err(|_| Status::INVALID_PARAMETER)?;
        let image = protocol(self.firmware, self.handle)?;
        self.load_options = options.to_vec();
        let record = image.as_ptr();
        // SAFETY: the loaded image record of a child that has not started is
        // the starter's to fill in.
        unsafe { (*record).load_options_size = size };
        // SAFETY: as above; the copy in `self` lives until the child ends.
        unsafe { (*record).load_options = self.load_options.as_mut_ptr().cast() };
        Ok(())
    }

    /// Runs the child until it returns or exits.
    pub fn start(mut self) -> Exit {
        self.loaded = false;
        let mut size = 0;
        let mut data: *mut u16 = ptr::null_mut();
        // SAFETY: StartImage runs the loaded image and writes the size and
        // a pool buffer of its exit data, or nothing.
        let status = unsafe {
            (boot(self.firmware).start_image)(self.handle.as_raw(), &raw mut size, &raw mut data)
        };
        let message = if data.is_null() {
            String::new()
        } else {
            // SAFETY: the exit data is `size` bytes of UTF-16 the child
            // allocated for the parent, until it is freed.
            let units = unsafe { slice::from_raw_parts(data, size / 2) };
            let text = units.split(|&unit| unit == 0).next().unwrap_or_default();
            let message = String::from_utf16_lossy(text);
            free_pool(self.firmware, data.cast());
            message
        };
        Exit { status, message }
    }
}

impl Drop for Child<'_> {
    fn drop(&mut self) {
        if self.loaded {
            unload(self.firmware, self.handle);
        }
    }
}

/// Ends the running image and returns to whoever started it, with `status`
/// and `message` as its reason, which the starter shows. Only a refusal by
/// the firmware comes back, as its status.
///
/// What the image still owns (pages, files) is not released by this: the
/// caller drops it first.
pub fn exit(firmware: &Firmware, status: Status, message: &str) -> Status {
    let units = crate::firmware::utf16z(message);
    let bytes = units.len() * 2;
    let mut data: *mut u16 = ptr::null_mut();
    if !message.is_empty() {
        let mut block = ptr::null_mut();
        // SAFETY: AllocatePool writes the new block's address into `block`.
        let allocated = unsafe {
            (boot(firmware).allocate_pool)(r_efi::system::LOADER_DATA, bytes, &raw mut block)
        };
        if !allocated.is_error() {
            // SAFETY: `block` holds `bytes` bytes, the size of `units`.
            unsafe { ptr::copy_nonoverlapping(units.as_ptr(), block.cast::<u16>(), units.len()) };
            data = block.cast();
        }
    }
    let size = if data.is_null() { 0 } else { bytes };
    // SAFETY: Exit takes this image's handle and an exit data block from
    // the pool, which the firmware passes on to the starter.
    unsafe { (boot(firmware).exit)(image_handle().as_raw(), status, size, data) }
}
