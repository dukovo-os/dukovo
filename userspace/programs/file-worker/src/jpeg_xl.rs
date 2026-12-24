// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JPEG XL pictures (ISO/IEC 18181), by the `jxl` crate.
//!
//! The crate has `unsafe` code in how it holds pixels, so no program reads
//! such a file within itself: only this one does, which has nothing but the
//! file (ADR 1054). The size is taken from the file's header and checked
//! against DukUI's [`Limits`] before any pixel is made, and against what a
//! pixel was measured to take of this process: an allocation that fails in
//! the crate would end it without an answer.

use std::panic::{self, AssertUnwindSafe};
use std::time::Instant;

use crate::pictures::{FRAMES_MAX, READING, side_of_frames};
use dukui_render::image::{Image, Limits, Profile};
use file_inside::Pixels;
use file_inside::words::MEMORY;
use file_work::inside::{Nothing, Picture};
use jxl::api::ExtraChannel;
use jxl::api::{AlphaMode, Event, JxlColorType, JxlDataFormat, JxlDecoder};
use jxl::api::{JxlColorProfile, JxlDecoderOptions, JxlOutputBuffer, JxlPixelFormat};

/// What else needs memory beside a picture: this program and the smaller
/// picture.
const BESIDE: u64 = 24 << 20;

// What a pixel takes of the process while it is decoded, the RGBA of 4 bytes
// included, rounded up from what was measured at 12 and 48 megapixels: a
// lossy picture takes 5 bytes, a lossless one 6, one with alpha 9 and a gray
// one 6.
const PIXEL: u64 = 6;
const PIXEL_WITH_ALPHA: u64 = 9;
/// An animation keeps frames that later ones are drawn over, as floating
/// point numbers.
const PIXEL_ANIMATED: u64 = 24;

/// The most pixels of a lossless picture that is read: 12 megapixels take
/// over a second, 48 more than the 4 that there are.
const SLOW_PIXELS: u64 = 32 << 20;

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

/// The picture of the file `file`, no side longer than `side`; of an
/// animation, its first frame.
///
/// # Errors
///
/// Why there is none.
pub fn decode(file: &[u8], side: u32) -> Result<Decoded, Nothing> {
    unless_it_panics(|| {
        let mut reading = Reading::open(file)?;
        let (pixels, _) = reading.frame(side)?;
        let (width, height) = (reading.across.into(), reading.along.into());
        Ok(Decoded { width, height, pixels })
    })
}

/// The frames of an animation, all of one size: so large that they fit what
/// an answer may have. None where the file is no animation, where its frames
/// cannot be read, or where there is but one.
#[must_use]
pub fn animation(file: &[u8], side: u32) -> Option<Pixels> {
    let moving = unless_it_panics(|| {
        let mut reading = Reading::open(file)?;
        if !reading.is_animated {
            return Err(Nothing::Unknown);
        }
        let count = count(file)?.min(FRAMES_MAX);
        let side = side_of_frames((reading.across, reading.along), side, count);
        let began = Instant::now();
        let mut picture = Picture { width: 0, height: 0, frames: Vec::new() };
        let mut bytes = Vec::new();
        while picture.frames.len() < count && began.elapsed() <= READING {
            // Of one that is cut short, what is there moves.
            let Ok((frame, delay)) = reading.frame(side) else { break };
            (picture.width, picture.height) = (frame.picture.width, frame.picture.height);
            picture.frames.push(delay);
            bytes.extend(frame.bytes);
            if !reading.has_more {
                break;
            }
        }
        Ok(Pixels { picture, bytes })
    });
    let is_whole = |moving: &Pixels| {
        let picture = &moving.picture;
        picture.frames.len() > 1 && picture.bytes() == Some(moving.bytes.len())
    };
    moving.ok().filter(is_whole)
}

/// What `work` returns; a file is damaged where the crate panics.
fn unless_it_panics<T>(work: impl FnOnce() -> Result<T, Nothing>) -> Result<T, Nothing> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(Nothing::Damaged))
}

/// How many frames the file shows, by their headers alone.
fn count(file: &[u8]) -> Result<usize, Nothing> {
    let mut options = options();
    options.scan_frames_only = true;
    let mut decoder = JxlDecoder::new(options);
    let mut input = file;
    // A file that is cut short has the frames up to there.
    while next(&mut decoder, &mut input, None).is_ok_and(|event| event != Event::Complete) {}
    Ok(decoder.scanned_frames().len())
}

fn options() -> JxlDecoderOptions {
    let mut options = JxlDecoderOptions::default();
    // Colors and alpha are counted: a picture of the most pixels with four
    // channels fits.
    options.sample_limit = usize::try_from(Limits::PIXELS * 4 + 1).ok();
    options.alpha_mode = AlphaMode::Unpremultiplied;
    options
}

/// A file whose header is read, and whose frames come one after the other.
struct Reading<'a> {
    decoder: JxlDecoder,
    input: &'a [u8],
    across: u16,
    along: u16,
    is_gray: bool,
    is_animated: bool,
    /// Whether a frame follows the last one read.
    has_more: bool,
    profile: Profile,
}

impl<'a> Reading<'a> {
    fn open(file: &'a [u8]) -> Result<Reading<'a>, Nothing> {
        let mut decoder = JxlDecoder::new(options());
        let mut input = file;
        if next(&mut decoder, &mut input, None)? != Event::BasicInfo {
            return Err(Nothing::Damaged);
        }
        let info = decoder.basic_info().ok_or(Nothing::Damaged)?;
        let (width, height) = info.size;
        let is_animated = info.animation.is_some();
        let channels = &info.extra_channels;
        // Ink has no colors without its own profile's conversion.
        if channels.iter().any(|channel| channel.ec_type == ExtraChannel::Black) {
            return Err(Nothing::Unknown);
        }
        let each = if is_animated {
            PIXEL_ANIMATED
        } else if channels.is_empty() {
            PIXEL
        } else {
            PIXEL_WITH_ALPHA
        };
        let channels = channels.len();
        let pixels = (width as u64).saturating_mul(height as u64);
        // Only a lossless picture has more than 4 bits a pixel, and a large
        // one of those takes more of the processor than there is.
        let is_slow = pixels > SLOW_PIXELS && file.len() as u64 > pixels / 2;
        let needed = pixels.saturating_mul(each).saturating_add(file.len() as u64 + BESIDE);
        let (Ok(across), Ok(along)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(Nothing::TooLarge);
        };
        if pixels > Limits::PIXELS || needed > MEMORY || is_slow {
            return Err(Nothing::TooLarge);
        }
        let embedded = decoder.embedded_color_profile();
        let is_gray = embedded.is_some_and(|profile| profile.channels() == 1);
        let color_type = if is_gray { JxlColorType::GrayscaleAlpha } else { JxlColorType::Rgba };
        let format = JxlPixelFormat {
            color_type,
            color_data_format: Some(JxlDataFormat::U8 { bit_depth: 8 }),
            // Alpha comes with the colors, and nothing else is shown.
            extra_channel_format: vec![None; channels],
        };
        decoder.set_pixel_format(format).map_err(|_| Nothing::Damaged)?;
        // A gray picture's profile is of one channel, and its pixels get
        // three.
        let profile = decoder.output_color_profile().filter(|_| !is_gray);
        let profile = profile
            .and_then(JxlColorProfile::try_as_icc)
            .filter(|icc| icc.len() <= Limits::PROFILE_BYTES)
            .map_or(Profile::Srgb, |icc| Profile::Icc(icc.as_slice().into()));
        let has_more = true;
        Ok(Reading { decoder, input, across, along, is_gray, is_animated, has_more, profile })
    }

    /// The next frame, no side longer than `side`, and how long it shows in
    /// milliseconds.
    fn frame(&mut self, side: u32) -> Result<(Pixels, u32), Nothing> {
        let (across, along) = (usize::from(self.across), usize::from(self.along));
        let row = across * if self.is_gray { 2 } else { 4 };
        // Room for RGBA, in whose start gray and alpha are put.
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(across * along * 4).map_err(|_| Nothing::TooLarge)?;
        rgba.resize(across * along * 4, 0);
        // The frame's header, then its pixels.
        if next(&mut self.decoder, &mut self.input, None)? != Event::FrameHeader {
            return Err(Nothing::Damaged);
        }
        let delay = self.decoder.frame_header().and_then(|header| header.duration);
        // Saturated by the cast, and what is no number is 0.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
        let delay = delay.unwrap_or(0.0).round() as u32;
        let mut buffers = [JxlOutputBuffer::new(&mut rgba[..row * along], along, row)];
        let event = next(&mut self.decoder, &mut self.input, Some(&mut buffers))?;
        let Event::FrameComplete { has_more_frames } = event else {
            return Err(Nothing::Damaged);
        };
        self.has_more = has_more_frames;
        if self.is_gray {
            // From the last pixel back, so that none is written over before
            // it is read.
            for pixel in (0..across * along).rev() {
                let (gray, alpha) = (rgba[pixel * 2], rgba[pixel * 2 + 1]);
                rgba[pixel * 4..pixel * 4 + 4].copy_from_slice(&[gray, gray, gray, alpha]);
            }
        }
        let side = u16::try_from(side).unwrap_or(u16::MAX);
        let small = Image::from_rgba_within(self.across, self.along, rgba, (side, side));
        let small = small.map_err(|_| Nothing::Damaged)?.with_profile(self.profile.clone());
        let picture = Picture {
            width: small.width().into(),
            height: small.height().into(),
            frames: Vec::new(),
        };
        Ok((Pixels { picture, bytes: small.drawn_pixels().to_vec() }, delay))
    }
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
    fn a_still_picture_is_no_animation() {
        assert_eq!(super::animation(&file(4, 4, 9, false), 8), None);
        assert_eq!(super::count(&file(4, 4, 9, false)), Ok(1));
    }

    #[test]
    fn what_a_pixel_takes_decides_what_is_too_large() {
        // 64 million pixels at 6 bytes each are more than the process has.
        assert_eq!(decode(&file(8000, 8000, 1, false), 64).unwrap_err(), Nothing::TooLarge);
        // With alpha, 48 million are.
        assert_eq!(decode(&file(8000, 6000, 1, true), 64).unwrap_err(), Nothing::TooLarge);
        // More than 4 bits a pixel of 36 megapixels is slow to read.
        let mut long = file(6000, 6000, 1, false);
        long.resize(6000 * 6000 / 2 + 1, 0);
        assert_eq!(decode(&long, 64).unwrap_err(), Nothing::TooLarge);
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
