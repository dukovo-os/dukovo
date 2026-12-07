// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The console's output, `ConOut` (Simple Text Output, UEFI 2.10, 12.4).
//!
//! The boot manager draws its menu on the screen itself, through
//! [`gop`](crate::gop); this is the text it falls back on without a
//! graphics output, and where the panic handler and the stub's failures
//! are written. [`Console`] implements `core::fmt::Write`, so
//! `write!(console, ...)` formats without allocating: the text is
//! converted to UTF-16 in pieces on the stack.

use core::fmt;
use core::ptr;

use r_efi::protocols::simple_text_output::Protocol;

use crate::devpath::DevicePath;
use crate::firmware::{Handle, check, running_system_table, system_table};
use crate::vars;
use crate::{Firmware, Result, Status};

/// The colors of the firmware's text attributes (UEFI 2.10, 12.4.9). A
/// background takes only the first eight.
pub mod color {
    /// Black.
    pub const BLACK: u8 = 0x00;
    /// Blue.
    pub const BLUE: u8 = 0x01;
    /// Green.
    pub const GREEN: u8 = 0x02;
    /// Cyan.
    pub const CYAN: u8 = 0x03;
    /// Red.
    pub const RED: u8 = 0x04;
    /// Magenta.
    pub const MAGENTA: u8 = 0x05;
    /// Brown.
    pub const BROWN: u8 = 0x06;
    /// Light gray.
    pub const LIGHT_GRAY: u8 = 0x07;
    /// Dark gray.
    pub const DARK_GRAY: u8 = 0x08;
    /// Light blue.
    pub const LIGHT_BLUE: u8 = 0x09;
    /// Light green.
    pub const LIGHT_GREEN: u8 = 0x0A;
    /// Light cyan.
    pub const LIGHT_CYAN: u8 = 0x0B;
    /// Light red.
    pub const LIGHT_RED: u8 = 0x0C;
    /// Light magenta.
    pub const LIGHT_MAGENTA: u8 = 0x0D;
    /// Yellow.
    pub const YELLOW: u8 = 0x0E;
    /// White.
    pub const WHITE: u8 = 0x0F;
}

/// UTF-16 units one `OutputString` call takes, with room after them for a
/// character that becomes two units and for the NUL.
const PIECE: usize = 64;

/// The firmware's text output.
pub struct Console<'fw> {
    firmware: &'fw Firmware,
}

impl<'fw> Console<'fw> {
    /// The console of the firmware.
    pub fn new(firmware: &'fw Firmware) -> Console<'fw> {
        Console { firmware }
    }

    /// Writes `text` at the cursor; a line feed also returns the cursor to
    /// the first column, which the firmware leaves alone.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` when the firmware has no console output, or its
    /// status.
    pub fn write(&self, text: &str) -> Result<()> {
        output(text)
    }

    /// Moves the cursor to `column` and `row`, counted from 0.
    ///
    /// # Errors
    ///
    /// The firmware's status; `EFI_UNSUPPORTED` for a place off the screen.
    pub fn set_cursor(&self, column: usize, row: usize) -> Result<()> {
        let out = out()?;
        // SAFETY: SetCursorPosition takes the protocol and a place.
        let status =
            unsafe { (out.set_cursor_position)(ptr::from_ref(out).cast_mut(), column, row) };
        check(status)
    }

    /// Clears the screen with the current background and puts the cursor
    /// in the first column of the first row.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn clear(&self) -> Result<()> {
        let out = out()?;
        // SAFETY: ClearScreen takes the protocol.
        let status = unsafe { (out.clear_screen)(ptr::from_ref(out).cast_mut()) };
        check(status)
    }

    /// The columns and rows of the current text mode.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn size(&self) -> Result<(usize, usize)> {
        let out = out()?;
        // SAFETY: the protocol's mode record is valid while boot services run.
        let mode = unsafe { out.mode.as_ref() }.ok_or(Status::NOT_FOUND)?;
        let number = usize::try_from(mode.mode).map_err(|_| Status::DEVICE_ERROR)?;
        let (mut columns, mut rows) = (0, 0);
        // SAFETY: QueryMode writes the columns and rows of one mode.
        let status = unsafe {
            (out.query_mode)(ptr::from_ref(out).cast_mut(), number, &raw mut columns, &raw mut rows)
        };
        check(status)?;
        Ok((columns, rows))
    }

    /// Sets the colors of the text written from now on, from [`color`]:
    /// the background is one of the first eight.
    ///
    /// # Errors
    ///
    /// The firmware's status.
    pub fn set_attributes(&self, foreground: u8, background: u8) -> Result<()> {
        let out = out()?;
        let attribute = usize::from(foreground) | usize::from(background) << 4;
        // SAFETY: SetAttribute takes the protocol and an attribute byte.
        let status = unsafe { (out.set_attribute)(ptr::from_ref(out).cast_mut(), attribute) };
        check(status)
    }

    /// The device path of the console's output, which may name several
    /// devices as instances: the variable `ConOut` the firmware keeps, or
    /// else the path of the handle it writes through. `None` when it has
    /// neither.
    ///
    /// # Errors
    ///
    /// The firmware's status, or `EFI_INVALID_PARAMETER` for a path that
    /// is not one.
    pub fn device_path(&self) -> Result<Option<DevicePath>> {
        if let Some(variable) = vars::get_variable(self.firmware, "ConOut", &vars::GLOBAL_VARIABLE)?
        {
            return DevicePath::from_bytes(&variable.data).map(Some);
        }
        let table = system_table(self.firmware);
        let Some(handle) = Handle::from_raw(table.console_out_handle) else {
            return Ok(None);
        };
        match DevicePath::of_handle(self.firmware, handle) {
            Err(Status::NOT_FOUND) => Ok(None),
            path => path.map(Some),
        }
    }
}

impl fmt::Write for Console<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        output(text).map_err(|_| fmt::Error)
    }
}

/// The firmware's `ConOut`, while boot services run.
fn out() -> Result<&'static Protocol> {
    let table = running_system_table().ok_or(Status::NOT_READY)?;
    // SAFETY: `con_out` is null or the firmware's output protocol, which
    // it keeps until boot services end.
    unsafe { table.con_out.as_ref() }.ok_or(Status::NOT_FOUND)
}

/// Writes `text` to `ConOut`; also the panic handler's way to the screen.
pub(crate) fn output(text: &str) -> Result<()> {
    let out = out()?;
    let mut units = [0u16; PIECE + 1];
    let mut length = 0;
    for character in text.chars() {
        // A line feed becomes two units. The firmware's console takes UCS-2,
        // one unit a character, so a character outside the Basic
        // Multilingual Plane (which UTF-16 would write as a pair the console
        // shows as two unknown characters) is a question mark.
        if length + 2 > PIECE {
            show(out, &mut units, length)?;
            length = 0;
        }
        if character == '\n' {
            units[length] = u16::from(b'\r');
            length += 1;
        }
        let character = if u32::from(character) > 0xFFFF { '?' } else { character };
        length += character.encode_utf16(&mut units[length..]).len();
    }
    show(out, &mut units, length)
}

/// Writes the first `length` units, with the NUL the firmware wants after.
fn show(out: &Protocol, units: &mut [u16; PIECE + 1], length: usize) -> Result<()> {
    if length == 0 {
        return Ok(());
    }
    units[length] = 0;
    // SAFETY: OutputString reads the NUL-terminated units.
    let status = unsafe { (out.output_string)(ptr::from_ref(out).cast_mut(), units.as_mut_ptr()) };
    check(status)
}
