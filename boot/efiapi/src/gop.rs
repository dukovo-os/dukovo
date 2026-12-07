// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen: the Graphics Output protocol (UEFI 2.10, 12.9).
//!
//! The boot manager keeps the firmware's current mode (so nothing flickers
//! between the firmware's logo, the menu and the kernel's own screen),
//! draws into a buffer of its own and sends the changed rows with
//! [`Gop::blt`], on the console's screen, which is every screen where the
//! firmware's console splitter draws on several. The stub reads the
//! current mode and the frame buffer's place for the kernel's framebuffer
//! tag (design 3.4.2) from [`Gop::open_framebuffer`]: a splitter that draws
//! on two screens has no frame buffer of its own.
//!
//! If the kernel finds no firmware screen on a machine with two graphics
//! cards, look at which outputs have a frame buffer and which carry the
//! Console Out Device protocol.

use alloc::vec::Vec;
use core::ptr::{self, NonNull};

use r_efi::protocols::graphics_output::{
    self, BLT_BUFFER_TO_VIDEO, BltPixel, ModeInformation, PIXEL_BIT_MASK,
    PIXEL_BLUE_GREEN_RED_RESERVED_8_BIT_PER_COLOR, PIXEL_RED_GREEN_BLUE_RESERVED_8_BIT_PER_COLOR,
    Protocol,
};

use crate::firmware::{
    Handle, check, free_pool, locate_handles, locate_protocol, offers, open_protocol, system_table,
};
use crate::{Firmware, Guid, Result, Status};

/// The protocol, with no interface, that marks a device the console
/// writes to (EDK II's `gEfiConsoleOutDeviceGuid`, which UEFI's console
/// drivers install): d3b36f2c-d551-11d4-9a46-0090273fc14d.
const CONSOLE_OUT_DEVICE: Guid = Guid::from_fields(
    0xd3b3_6f2c,
    0xd551,
    0x11d4,
    0x9a,
    0x46,
    &[0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
);

/// The bit masks of a pixel in a mode that gives them
/// ([`PixelFormat::Bitmask`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelBitmask {
    /// The bits of the red component.
    pub red: u32,
    /// The bits of the green component.
    pub green: u32,
    /// The bits of the blue component.
    pub blue: u32,
    /// The bits no component uses.
    pub reserved: u32,
}

/// How the frame buffer holds a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// Four bytes, red first, then green, blue and an unused one.
    RedGreenBlue,
    /// Four bytes, blue first, then green, red and an unused one.
    BlueGreenRed,
    /// Four bytes whose components the masks give.
    Bitmask(PixelBitmask),
    /// No frame buffer is reachable: the screen takes only [`Gop::blt`].
    BltOnly,
}

/// One mode of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeInfo {
    /// The mode's number, for [`Gop::set_mode`].
    pub number: u32,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The pixels in a scan line of the frame buffer, which may be more
    /// than the width.
    pub pixels_per_scan_line: u32,
    /// How the frame buffer holds a pixel.
    pub format: PixelFormat,
}

/// Where the frame buffer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Framebuffer {
    /// The physical address of its first byte.
    pub base: u64,
    /// Its size in bytes.
    pub size: usize,
}

/// A pixel of the buffer [`Gop::blt`] takes: blue, green and red bytes and
/// one the firmware ignores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Pixel {
    /// The blue component.
    pub blue: u8,
    /// The green component.
    pub green: u8,
    /// The red component.
    pub red: u8,
    /// Unused.
    pub reserved: u8,
}

/// A rectangle of a pixel buffer and where it goes on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blit {
    /// The column of the buffer the rectangle starts at.
    pub source_x: usize,
    /// The row of the buffer the rectangle starts at.
    pub source_y: usize,
    /// The column of the screen it goes to.
    pub destination_x: usize,
    /// The row of the screen it goes to.
    pub destination_y: usize,
    /// The width of the rectangle in pixels.
    pub width: usize,
    /// The height of the rectangle in pixels.
    pub height: usize,
}

/// The firmware's screen.
pub struct Gop<'fw> {
    firmware: &'fw Firmware,
    protocol: NonNull<Protocol>,
}

impl<'fw> Gop<'fw> {
    /// The screen the console draws on, or else the first the firmware has.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` when there is no graphics output.
    pub fn open(firmware: &'fw Firmware) -> Result<Gop<'fw>> {
        let console = Handle::from_raw(system_table(firmware).console_out_handle);
        let on_console = console.and_then(|handle| {
            open_protocol(firmware, handle, &graphics_output::PROTOCOL_GUID).ok()
        });
        let protocol = match on_console {
            Some(protocol) => protocol,
            None => locate_protocol(firmware, &graphics_output::PROTOCOL_GUID)?,
        };
        Ok(Gop { firmware, protocol })
    }

    /// The screen whose frame buffer the kernel takes: of the graphics
    /// outputs with a frame buffer, the first that the console writes to,
    /// or else the first. Linux's EFI stub chooses the same way.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` when no graphics output has a frame buffer.
    pub fn open_framebuffer(firmware: &'fw Firmware) -> Result<Gop<'fw>> {
        let mut first = None;
        for handle in locate_handles(firmware, &graphics_output::PROTOCOL_GUID)? {
            let Ok(protocol) = open_protocol(firmware, handle, &graphics_output::PROTOCOL_GUID)
            else {
                continue;
            };
            let gop = Gop { firmware, protocol };
            if gop.framebuffer().is_none() {
                continue;
            }
            if offers(firmware, handle, &CONSOLE_OUT_DEVICE) {
                return Ok(gop);
            }
            first.get_or_insert(gop);
        }
        first.ok_or(Status::NOT_FOUND)
    }

    /// The current mode.
    pub fn mode(&self) -> ModeInfo {
        let mode = self.record();
        // SAFETY: the mode record's `info` points to the current mode's
        // information while boot services run.
        let info = unsafe { &*mode.info };
        describe(mode.mode, info)
    }

    /// Where the frame buffer is, unless the mode has none to write to: a
    /// mode that takes only [`Gop::blt`], or one that gives no address, as
    /// a console splitter's over several screens does.
    pub fn framebuffer(&self) -> Option<Framebuffer> {
        if self.mode().format == PixelFormat::BltOnly {
            return None;
        }
        let mode = self.record();
        (mode.frame_buffer_base != 0 && mode.frame_buffer_size != 0)
            .then_some(Framebuffer { base: mode.frame_buffer_base, size: mode.frame_buffer_size })
    }

    /// Every mode the screen has, the current one among them.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn modes(&self) -> Result<Vec<ModeInfo>> {
        let count = self.record().max_mode;
        (0..count).map(|number| self.query_mode(number)).collect()
    }

    /// Switches to mode `number`, which clears the screen.
    ///
    /// # Errors
    ///
    /// `EFI_UNSUPPORTED` for a mode the screen does not have, or the
    /// firmware's status.
    pub fn set_mode(&self, number: u32) -> Result<()> {
        // SAFETY: SetMode takes the protocol and a mode number.
        let status = unsafe { (self.protocol.as_ref().set_mode)(self.protocol.as_ptr(), number) };
        check(status)
    }

    /// Copies a rectangle of `buffer`, a picture `buffer_width` pixels
    /// wide, to the screen. The firmware clips nothing: the rectangle
    /// lies inside the buffer and inside the screen.
    ///
    /// # Errors
    ///
    /// `EFI_INVALID_PARAMETER` when the rectangle reaches outside the
    /// buffer, or the firmware's status for one outside the screen.
    pub fn blt(&self, buffer: &[Pixel], buffer_width: usize, area: &Blit) -> Result<()> {
        let right = area.source_x.checked_add(area.width).ok_or(Status::INVALID_PARAMETER)?;
        let bottom = area.source_y.checked_add(area.height).ok_or(Status::INVALID_PARAMETER)?;
        let end = bottom.checked_mul(buffer_width).ok_or(Status::INVALID_PARAMETER)?;
        if right > buffer_width || end > buffer.len() {
            return Err(Status::INVALID_PARAMETER);
        }
        // SAFETY: Blt reads `height` rows of `width` pixels from the buffer,
        // a row after another `buffer_width * 4` bytes apart, which the
        // checks above keep inside `buffer`; it does not write to it.
        let status = unsafe {
            (self.protocol.as_ref().blt)(
                self.protocol.as_ptr(),
                buffer.as_ptr().cast::<BltPixel>().cast_mut(),
                BLT_BUFFER_TO_VIDEO,
                area.source_x,
                area.source_y,
                area.destination_x,
                area.destination_y,
                area.width,
                area.height,
                buffer_width * size_of::<Pixel>(),
            )
        };
        check(status)
    }

    /// The protocol's mode record.
    fn record(&self) -> &graphics_output::Mode {
        // SAFETY: the mode record is valid while boot services run, and
        // `self` borrows the firmware that keeps them running.
        unsafe { &*self.protocol.as_ref().mode }
    }

    /// The information of mode `number`.
    fn query_mode(&self, number: u32) -> Result<ModeInfo> {
        let mut size = 0;
        let mut info: *mut ModeInformation = ptr::null_mut();
        // SAFETY: QueryMode writes the size and a pool buffer holding the
        // mode's information.
        let status = unsafe {
            (self.protocol.as_ref().query_mode)(
                self.protocol.as_ptr(),
                number,
                &raw mut size,
                &raw mut info,
            )
        };
        check(status)?;
        // SAFETY: on success `info` is the information, until it is freed.
        let mode = describe(number, unsafe { &*info });
        free_pool(self.firmware, info.cast());
        Ok(mode)
    }
}

/// The mode `number` as the firmware's information says it.
fn describe(number: u32, info: &ModeInformation) -> ModeInfo {
    let format = match info.pixel_format {
        PIXEL_RED_GREEN_BLUE_RESERVED_8_BIT_PER_COLOR => PixelFormat::RedGreenBlue,
        PIXEL_BLUE_GREEN_RED_RESERVED_8_BIT_PER_COLOR => PixelFormat::BlueGreenRed,
        PIXEL_BIT_MASK => PixelFormat::Bitmask(PixelBitmask {
            red: info.pixel_information.red_mask,
            green: info.pixel_information.green_mask,
            blue: info.pixel_information.blue_mask,
            reserved: info.pixel_information.reserved_mask,
        }),
        // `PixelBltOnly`, and any format a later specification adds, which
        // the kernel cannot be told of as a frame buffer.
        _ => PixelFormat::BltOnly,
    };
    ModeInfo {
        number,
        width: info.horizontal_resolution,
        height: info.vertical_resolution,
        pixels_per_scan_line: info.pixels_per_scan_line,
        format,
    }
}
