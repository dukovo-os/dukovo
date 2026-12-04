// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The framebuffer the kernel is told of, from the firmware's graphics mode
//! (ADR 0961).
//!
//! The stub reads the current mode of the Graphics Output Protocol (GOP) and
//! asks [`from_gop`] for the framebuffer tag's fields, as GRUB's `efi_gop`
//! driver fills them in: 32 bits per pixel, a pitch of four bytes for each
//! pixel of a scan line, and the position and size of each color from the
//! mode's pixel format. A mode that GOP can only draw with `Blt` has no
//! framebuffer to name, and GRUB passes the kernel none; neither does this.
//!
//! The kernel checks the address against the memory map before it maps it
//! (`radix_bootinfo::MemoryMap::names_memory_in`), so a firmware that names
//! an address with no screen behind it costs the screen, not memory.

use core::fmt;

/// The pixel formats of GOP's `EFI_GRAPHICS_PIXEL_FORMAT` (UEFI 2.10, section
/// 12.9), without the `Pixel` of their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// `PixelRedGreenBlueReserved8BitPerColor`: red in the lowest byte.
    RedGreenBlueReserved8BitPerColor,
    /// `PixelBlueGreenRedReserved8BitPerColor`: blue in the lowest byte.
    BlueGreenRedReserved8BitPerColor,
    /// `PixelBitMask`: the bits of each color, from `EFI_PIXEL_BITMASK`.
    BitMask {
        /// The bits of red.
        red: u32,
        /// The bits of green.
        green: u32,
        /// The bits of blue.
        blue: u32,
        /// The bits no color uses.
        reserved: u32,
    },
    /// `PixelBltOnly`: no linear framebuffer.
    BltOnly,
}

/// Where a color's bits are in a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// The number of the lowest bit.
    pub position: u8,
    /// How many bits.
    pub size: u8,
}

/// Where the three colors are in a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    /// Red's bits.
    pub red: Field,
    /// Green's bits.
    pub green: Field,
    /// Blue's bits.
    pub blue: Field,
}

/// The framebuffer tag's fields: a 32-bit RGB screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Framebuffer {
    /// Physical address of the first pixel.
    pub address: u64,
    /// Bytes from one scan line to the next.
    pub pitch: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Where the colors are in each pixel.
    pub rgb: Rgb,
}

/// Why a graphics mode cannot be named to the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramebufferError {
    /// Two of the mode's bit masks share a bit.
    MasksOverlap,
    /// A color's mask is empty or is more than one run of bits.
    MaskNotOneRun,
    /// The masks' highest bit is below bit 31, so the pixel is narrower than
    /// 32 bits, the one pixel size the kernel draws.
    NotThirtyTwoBits,
    /// The scan line is longer than a pitch of 32 bits can say.
    PitchTooLarge,
}

impl fmt::Display for FramebufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FramebufferError::MasksOverlap => "the graphics mode's color masks overlap",
            FramebufferError::MaskNotOneRun => {
                "a color of the graphics mode is not one run of bits in a pixel"
            }
            FramebufferError::NotThirtyTwoBits => "the graphics mode's pixels are not 32 bits",
            FramebufferError::PitchTooLarge => "the graphics mode's scan line is too long",
        })
    }
}

impl core::error::Error for FramebufferError {}

/// The framebuffer for GOP's current mode: `base` is `FrameBufferBase`, and
/// the rest come from the mode's `EFI_GRAPHICS_OUTPUT_MODE_INFORMATION`.
/// `None` for a mode with no linear framebuffer.
///
/// # Errors
///
/// [`FramebufferError`] for a bit-mask mode whose pixels are not 32 bits wide
/// or whose masks are not one run of bits for each color, and for a scan line
/// too long for the pitch.
pub fn from_gop(
    base: u64,
    pixels_per_scan_line: u32,
    width: u32,
    height: u32,
    format: PixelFormat,
) -> Result<Option<Framebuffer>, FramebufferError> {
    let rgb = match format {
        PixelFormat::BltOnly => return Ok(None),
        PixelFormat::RedGreenBlueReserved8BitPerColor => {
            rgb_of_bytes(Field { position: 0, size: 8 }, Field { position: 16, size: 8 })
        }
        PixelFormat::BlueGreenRedReserved8BitPerColor => {
            rgb_of_bytes(Field { position: 16, size: 8 }, Field { position: 0, size: 8 })
        }
        PixelFormat::BitMask { red, green, blue, reserved } => {
            rgb_of_masks(red, green, blue, reserved)?
        }
    };
    let pitch = pixels_per_scan_line.checked_mul(4).ok_or(FramebufferError::PitchTooLarge)?;
    Ok(Some(Framebuffer { address: base, pitch, width, height, rgb }))
}

/// The colors of a format with a byte for each, green between red and blue.
fn rgb_of_bytes(red: Field, blue: Field) -> Rgb {
    Rgb { red, green: Field { position: 8, size: 8 }, blue }
}

fn rgb_of_masks(red: u32, green: u32, blue: u32, reserved: u32) -> Result<Rgb, FramebufferError> {
    // The masks share no bit if no bit is counted twice.
    let counted = red.count_ones() + green.count_ones() + blue.count_ones() + reserved.count_ones();
    if counted != (red | green | blue | reserved).count_ones() {
        return Err(FramebufferError::MasksOverlap);
    }
    // The pixel is as wide as its highest bit, as GRUB reckons it.
    if (red | green | blue | reserved).leading_zeros() != 0 {
        return Err(FramebufferError::NotThirtyTwoBits);
    }
    let field = |mask: u32| {
        if mask == 0 {
            return Err(FramebufferError::MaskNotOneRun);
        }
        let position = mask.trailing_zeros();
        let size = (mask >> position).trailing_ones();
        // A run of `size` ones, `position` bits up, is the whole mask.
        if mask != (u32::MAX >> (32 - size)) << position {
            return Err(FramebufferError::MaskNotOneRun);
        }
        // Both are at most 32.
        Ok(Field { position: position as u8, size: size as u8 })
    };
    Ok(Rgb { red: field(red)?, green: field(green)?, blue: field(blue)? })
}

#[cfg(test)]
mod tests;
