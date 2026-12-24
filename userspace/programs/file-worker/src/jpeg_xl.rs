// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JPEG XL pictures (ISO/IEC 18181), by the `jxl` crate.
//!
//! The crate has `unsafe` code in how it holds pixels, so no program reads
//! such a file within itself: only this one does, which has nothing but the
//! file (ADR 1054). The size is taken from the file's header and checked
//! against DukUI's [`Limits`] before any pixel is made. Of an animation the
//! first frame is shown.

use std::panic::{self, AssertUnwindSafe};

use dukui_render::image::{Image, Limits, PixelFormat, Profile};
use file_inside::Pixels;
use file_inside::words::MEMORY;
use file_work::inside::{Nothing, Picture};
use jxl::api::ExtraChannel;
use jxl::api::{AlphaMode, Event, JxlColorType, JxlDataFormat, JxlDecoder};
use jxl::api::{JxlColorProfile, JxlDecoderOptions, JxlOutputBuffer, JxlPixelFormat};

/// What else needs memory beside a picture.
const BESIDE: u64 = 48 << 20;

/// About what a pixel takes while it is decoded: its channels as floating
/// point numbers, and the bytes made of them.
const PIXEL: u64 = 12;

/// Whether a file that begins with `start` is JPEG XL: a codestream, or one
/// in the container of boxes.
#[must_use]
pub fn is_one(start: &[u8]) -> bool {
    start.starts_with(&[0xff, 0x0a]) || start.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n")
}

/// A decoded file: its size as it stands, and the picture no side longer
/// than what was asked for.
#[derive(Debug)]
pub struct Decoded {
    /// The width of the whole picture.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// The picture that is shown.
    pub pixels: Pixels,
}

/// The picture of the file `file`, no side longer than `side`.
///
/// # Errors
///
/// Why there is none.
pub fn decode(file: &[u8], side: u32) -> Result<Decoded, Nothing> {
    let decoded = panic::catch_unwind(AssertUnwindSafe(|| first_frame(file)));
    let (image, width, height) = decoded.unwrap_or(Err(Nothing::Damaged))?;
    let small = image.thumbnail(u16::try_from(side).unwrap_or(u16::MAX));
    let picture =
        Picture { width: small.width().into(), height: small.height().into(), frames: Vec::new() };
    let pixels = Pixels { picture, bytes: small.drawn_pixels().to_vec() };
    Ok(Decoded { width, height, pixels })
}

/// Reads on to the next thing that the decoder has found.
fn next(
    decoder: &mut JxlDecoder,
    input: &mut &[u8],
    buffers: Option<&mut [JxlOutputBuffer<'_>]>,
) -> Result<Event, Nothing> {
    match decoder.process(input, buffers, None) {
        // The whole file was given at once.
        Ok(Event::NeedMoreInput { .. }) | Err(_) => Err(Nothing::Damaged),
        Ok(event) => Ok(event),
    }
}

/// The first frame of the file, and the picture's size.
fn first_frame(file: &[u8]) -> Result<(Image, u32, u32), Nothing> {
    let mut options = JxlDecoderOptions::default();
    // Colors and alpha are counted: a picture of the most pixels with four
    // channels fits.
    options.sample_limit = usize::try_from(Limits::PIXELS * 4 + 1).ok();
    options.alpha_mode = AlphaMode::Unpremultiplied;
    let mut decoder = JxlDecoder::new(options);
    let mut input = file;
    if next(&mut decoder, &mut input, None)? != Event::BasicInfo {
        return Err(Nothing::Damaged);
    }
    let info = decoder.basic_info().ok_or(Nothing::Damaged)?;
    let (width, height) = info.size;
    let channels = info.extra_channels.len();
    // Ink has no colors without its own profile's conversion.
    if info.extra_channels.iter().any(|channel| channel.ec_type == ExtraChannel::Black) {
        return Err(Nothing::Unknown);
    }
    let pixels = (width as u64).saturating_mul(height as u64);
    let needed = pixels.saturating_mul(PIXEL).saturating_add(file.len() as u64 + BESIDE);
    let (Ok(across), Ok(along)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(Nothing::TooLarge);
    };
    if pixels > Limits::PIXELS || needed > MEMORY {
        return Err(Nothing::TooLarge);
    }
    let is_gray = decoder.embedded_color_profile().is_some_and(|profile| profile.channels() == 1);
    let (color_type, samples) =
        if is_gray { (JxlColorType::GrayscaleAlpha, 2) } else { (JxlColorType::Rgba, 4) };
    let format = JxlPixelFormat {
        color_type,
        color_data_format: Some(JxlDataFormat::U8 { bit_depth: 8 }),
        // Alpha comes with the colors, and nothing else is shown.
        extra_channel_format: vec![None; channels],
    };
    decoder.set_pixel_format(format).map_err(|_| Nothing::Damaged)?;
    // A gray picture's profile is of one channel, and its pixels get three.
    let profile = decoder.output_color_profile().filter(|_| !is_gray);
    let profile = profile
        .and_then(JxlColorProfile::try_as_icc)
        .filter(|icc| icc.len() <= Limits::PROFILE_BYTES)
        .map_or(Profile::Srgb, |icc| Profile::Icc(icc.as_slice().into()));
    let row = usize::from(across) * samples;
    let mut bytes = vec![0; row * usize::from(along)];
    // The frame's header, then its pixels.
    if next(&mut decoder, &mut input, None)? != Event::FrameHeader {
        return Err(Nothing::Damaged);
    }
    let mut buffers = [JxlOutputBuffer::new(&mut bytes, along.into(), row)];
    let event = next(&mut decoder, &mut input, Some(&mut buffers))?;
    if !matches!(event, Event::FrameComplete { .. }) {
        return Err(Nothing::Damaged);
    }
    if is_gray {
        let pairs = bytes.as_chunks::<2>().0;
        bytes = pairs.iter().flat_map(|&[gray, alpha]| [gray, gray, gray, alpha]).collect();
    }
    let image = Image::from_pixels(across, along, PixelFormat::Rgba8, profile, bytes);
    let image = image.map_err(|_| Nothing::Damaged)?;
    Ok((image, width as u32, height as u32))
}

#[cfg(test)]
pub(crate) mod tests {
    use file_work::inside::Nothing;

    use super::{decode, is_one};

    /// Bits as JPEG XL has them: each byte is filled from its lowest.
    #[derive(Default)]
    struct Bits {
        bytes: Vec<u8>,
        count: usize,
    }

    impl Bits {
        fn put(&mut self, length: usize, value: u32) {
            for bit in 0..length {
                if self.count.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let last = self.bytes.len() - 1;
                self.bytes[last] |= u8::from(value & (1 << bit) != 0) << (self.count % 8);
                self.count += 1;
            }
        }

        fn align(&mut self) {
            self.count = self.bytes.len() * 8;
        }

        /// An entropy code of `contexts` contexts, all the same, that only
        /// ever says `symbol`, in no bits.
        fn code(&mut self, contexts: usize, symbol: u32) {
            // No copies of what came before.
            self.put(1, 0);
            if contexts > 1 {
                // A map of no bits an entry: each context uses code 0.
                self.put(1, 1);
                self.put(2, 0);
            }
            // A prefix code, whose numbers are the symbols themselves.
            self.put(1, 1);
            self.put(4, 15);
            if symbol == 0 {
                // An alphabet of one.
                self.put(1, 0);
                return;
            }
            // An alphabet of `symbol + 1`, a simple code with one symbol.
            let log = symbol.ilog2();
            self.put(1, 1);
            self.put(4, log);
            self.put(log as usize, symbol - (1 << log));
            self.put(2, 1);
            self.put(2, 0);
            self.put(32 - symbol.leading_zeros() as usize, symbol);
        }
    }

    /// A lossless codestream of `width` by `height` pixels, each at most
    /// 256, whose every channel is `value`, with alpha or without.
    pub(crate) fn file(width: u32, height: u32, value: u32, has_alpha: bool) -> Vec<u8> {
        let mut bits = Bits::default();
        bits.put(16, 0x0aff);
        // The height, then no ratio, then the width.
        bits.put(1, 0);
        bits.put(2, 1);
        bits.put(13, height - 1);
        bits.put(3, 0);
        bits.put(2, 1);
        bits.put(13, width - 1);
        // The metadata: not all as usual, nothing extra, 8 bits, small
        // buffers, the alpha, no XYB, sRGB, no extensions.
        bits.put(2, 0);
        bits.put(1, 0);
        bits.put(2, 0);
        bits.put(1, 1);
        bits.put(2, u32::from(has_alpha));
        if has_alpha {
            bits.put(1, 1);
        }
        bits.put(1, 0);
        bits.put(1, 1);
        bits.put(2, 0);
        // The usual transform data.
        bits.put(1, 1);
        bits.align();
        // The frame's header: a regular, lossless one of no flags, not
        // YCbCr, not made larger, groups of 256, one pass, the whole canvas.
        bits.put(1, 0);
        bits.put(2, 0);
        bits.put(1, 1);
        bits.put(2, 0);
        bits.put(1, 0);
        bits.put(2, 0);
        if has_alpha {
            bits.put(2, 0);
        }
        bits.put(2, 1);
        bits.put(2, 0);
        bits.put(1, 0);
        // It replaces what was there, the alpha too, and is the last one.
        bits.put(2, 0);
        if has_alpha {
            bits.put(2, 0);
        }
        bits.put(1, 1);
        // No name, no filters, no extensions.
        bits.put(2, 0);
        bits.put(1, 0);
        bits.put(1, 0);
        bits.put(2, 0);
        bits.put(2, 0);
        bits.put(2, 0);
        // The one section, after its length.
        let mut section = Bits::default();
        // The usual quantization, no tree for all, a header of its own with
        // the usual weights and no transforms.
        section.put(1, 1);
        section.put(1, 0);
        section.put(1, 0);
        section.put(1, 1);
        section.put(2, 0);
        // A tree of one leaf: it predicts zero, and every pixel is the
        // residual, which is twice its value.
        section.code(6, 0);
        section.code(1, value * 2);
        bits.put(1, 0);
        bits.align();
        bits.put(2, 0);
        bits.put(10, u32::try_from(section.bytes.len()).unwrap());
        bits.align();
        bits.bytes.extend(section.bytes);
        bits.bytes
    }

    /// `codestream` in the container of boxes.
    fn contained(codestream: &[u8]) -> Vec<u8> {
        let mut out = b"\0\0\0\x0cJXL \r\n\x87\n\0\0\0\x14ftypjxl \0\0\0\0jxl ".to_vec();
        out.extend(u32::try_from(codestream.len() + 8).unwrap().to_be_bytes());
        out.extend(b"jxlc");
        out.extend(codestream);
        out
    }

    #[test]
    fn a_codestream_and_a_container_are_shown() {
        for file in [file(40, 20, 9, false), contained(&file(40, 20, 9, false))] {
            assert!(is_one(&file));
            let decoded = decode(&file, 10).unwrap();
            assert_eq!((decoded.width, decoded.height), (40, 20));
            let picture = &decoded.pixels.picture;
            assert_eq!((picture.width, picture.height), (10, 5));
            assert_eq!(decoded.pixels.bytes[..4], [9, 9, 9, 255]);
        }
    }

    #[test]
    fn colors_come_multiplied_by_alpha() {
        let decoded = decode(&file(2, 2, 128, true), 64).unwrap();
        assert_eq!(decoded.pixels.bytes, [64, 64, 64, 128].repeat(4));
    }

    #[test]
    fn a_picture_too_large_to_hold_is_refused_from_its_header() {
        assert_eq!(decode(&file(8192, 8192, 1, false), 64).unwrap_err(), Nothing::TooLarge);
        assert!(!is_one(b"\xff\xd8\xff"));
    }

    #[test]
    fn a_broken_file_never_panics() {
        for file in [file(3, 3, 9, true), contained(&file(3, 3, 9, false))] {
            for cut in 0..file.len() {
                assert!(decode(&file[..cut], 8).is_err(), "{cut}");
            }
            let mut broken = file.clone();
            for at in 0..file.len() {
                for byte in [0, 1, 0x7f, 0x80, 0xff] {
                    broken[at] = byte;
                    let _ = decode(&broken, 8);
                }
                broken[at] = file[at];
            }
        }
    }
}
