// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const BASE: u64 = 0xfd00_0000;

fn field(position: u8, size: u8) -> Field {
    Field { position, size }
}

/// The colors of a byte each, red at `red` and blue at `blue`.
fn bytes(red: u8, blue: u8) -> Rgb {
    Rgb { red: field(red, 8), green: field(8, 8), blue: field(blue, 8) }
}

fn mask(red: u32, green: u32, blue: u32, reserved: u32) -> PixelFormat {
    PixelFormat::BitMask { red, green, blue, reserved }
}

fn rgb_of(format: PixelFormat) -> Result<Rgb, FramebufferError> {
    from_gop(BASE, 1024, 1024, 768, format).map(|screen| screen.unwrap().rgb)
}

#[test]
fn framebuffer_named_formats() {
    // The scan line is 2048 pixels, 8192 bytes, though the screen shows 1920.
    let rgb = from_gop(BASE, 2048, 1920, 1080, PixelFormat::RedGreenBlueReserved8BitPerColor);
    assert_eq!(
        rgb,
        Ok(Some(Framebuffer {
            address: BASE,
            pitch: 8192,
            width: 1920,
            height: 1080,
            rgb: bytes(0, 16)
        }))
    );
    let bgr = from_gop(BASE, 2048, 1920, 1080, PixelFormat::BlueGreenRedReserved8BitPerColor);
    assert_eq!(
        bgr,
        Ok(Some(Framebuffer {
            address: BASE,
            pitch: 8192,
            width: 1920,
            height: 1080,
            rgb: bytes(16, 0)
        }))
    );
}

#[test]
fn framebuffer_a_mode_drawn_only_with_blt_has_none() {
    assert_eq!(from_gop(BASE, 1024, 1024, 768, PixelFormat::BltOnly), Ok(None));
    // Whatever address and size such a mode reports.
    assert_eq!(from_gop(0, 0, 0, 0, PixelFormat::BltOnly), Ok(None));
}

#[test]
fn framebuffer_bit_masks_say_what_the_named_formats_say() {
    assert_eq!(
        rgb_of(mask(0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000)),
        rgb_of(PixelFormat::BlueGreenRedReserved8BitPerColor)
    );
    assert_eq!(
        rgb_of(mask(0x0000_00ff, 0x0000_ff00, 0x00ff_0000, 0xff00_0000)),
        rgb_of(PixelFormat::RedGreenBlueReserved8BitPerColor)
    );
    // The reserved byte need not be the top one.
    assert_eq!(
        rgb_of(mask(0xff00_0000, 0x00ff_0000, 0x0000_ff00, 0x0000_00ff)),
        Ok(Rgb { red: field(24, 8), green: field(16, 8), blue: field(8, 8) })
    );
}

#[test]
fn framebuffer_bit_masks_of_ten_bits_and_of_one() {
    // 2-10-10-10, as some firmware has for a deep-color screen.
    assert_eq!(
        rgb_of(mask(0x3ff0_0000, 0x000f_fc00, 0x0000_03ff, 0xc000_0000)),
        Ok(Rgb { red: field(20, 10), green: field(10, 10), blue: field(0, 10) })
    );
    // A color in the top bit alone: the shifts at the ends of the range.
    assert_eq!(
        rgb_of(mask(0x8000_0000, 0x00ff_0000, 0x0000_00ff, 0x7f00_ff00)),
        Ok(Rgb { red: field(31, 1), green: field(16, 8), blue: field(0, 8) })
    );
}

#[test]
fn framebuffer_refuses_masks_it_cannot_say() {
    // Two masks share a bit: red and green, then green and reserved.
    assert_eq!(
        rgb_of(mask(0x00ff_0000, 0x00ff_0000, 0x0000_00ff, 0xff00_0000)),
        Err(FramebufferError::MasksOverlap)
    );
    assert_eq!(
        rgb_of(mask(0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xffff_0000)),
        Err(FramebufferError::MasksOverlap)
    );
    // Not 32 bits: 24 with no reserved byte, and 16 bits of 5-6-5.
    assert_eq!(
        rgb_of(mask(0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0)),
        Err(FramebufferError::NotThirtyTwoBits)
    );
    assert_eq!(rgb_of(mask(0xf800, 0x07e0, 0x001f, 0)), Err(FramebufferError::NotThirtyTwoBits));
    // A color that is two runs, and one that is none.
    assert_eq!(
        rgb_of(mask(0x0f0f_0000, 0x0000_ff00, 0x0000_00ff, 0xf0f0_0000)),
        Err(FramebufferError::MaskNotOneRun)
    );
    assert_eq!(
        rgb_of(mask(0, 0x0000_ff00, 0x0000_00ff, 0xffff_0000)),
        Err(FramebufferError::MaskNotOneRun)
    );
    assert_eq!(
        rgb_of(mask(0x00ff_0000, 0, 0x0000_00ff, 0xff00_ff00)),
        Err(FramebufferError::MaskNotOneRun)
    );
    assert_eq!(rgb_of(mask(u32::MAX, 0, 0, 0)), Err(FramebufferError::MaskNotOneRun));
}

#[test]
fn framebuffer_pitch_is_four_bytes_a_pixel_and_must_fit() {
    let format = PixelFormat::BlueGreenRedReserved8BitPerColor;
    assert_eq!(from_gop(BASE, 0x3fff_ffff, 1, 1, format).unwrap().unwrap().pitch, 0xffff_fffc);
    assert_eq!(from_gop(BASE, 0x4000_0000, 1, 1, format), Err(FramebufferError::PitchTooLarge));
    assert_eq!(from_gop(BASE, u32::MAX, 1, 1, format), Err(FramebufferError::PitchTooLarge));
    assert_eq!(from_gop(BASE, 0, 1, 1, format).unwrap().unwrap().pitch, 0);
}

#[test]
fn framebuffer_errors_say_what_is_wrong() {
    for (error, text) in [
        (FramebufferError::MasksOverlap, "the graphics mode's color masks overlap"),
        (
            FramebufferError::MaskNotOneRun,
            "a color of the graphics mode is not one run of bits in a pixel",
        ),
        (FramebufferError::NotThirtyTwoBits, "the graphics mode's pixels are not 32 bits"),
        (FramebufferError::PitchTooLarge, "the graphics mode's scan line is too long"),
    ] {
        assert_eq!(error.to_string(), text);
    }
}
