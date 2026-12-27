// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading picture files: PNG, JPEG, GIF, WebP, SVG, TIFF, BMP, ICO and
//! QOI (section 22.5 of the DukUI design).
//!
//! A file is first known by its signature, then its header is checked
//! against [`Limits`] before any pixel buffer is made, so a file that
//! claims a vast picture costs nothing to refuse. What a decoder would
//! size from the file beyond the header is bounded too: each WebP frame's
//! own size and metadata chunks (`webp`), a PNG's compressed profile, a
//! GIF frame's buffer, an SVG's entities and depth (`svg`), and the layers
//! and work an SVG takes to draw (`svg::cost`). A raster picture is
//! decoded whole, its rows made RGBA in the decoder's buffer, turned
//! upright from its Exif orientation and shrunk to the size it is shown
//! at; an SVG is drawn at that size. Every decoder is written in safe
//! Rust, and SVG is drawn without scripts, animation, or any file or link
//! it names.

use std::io::{BufRead, Cursor, Read, Seek};
use std::num::NonZeroU64;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use super::exif;
use super::scale::{Orientation, Pixels};
use super::{Alpha, Image, ImageError, Profile};
use super::{bmp, ico, qoi, tiff_file};

mod svg;
mod webp;

/// The limits every decode checks before it makes a pixel buffer
/// (section 42.2 of the DukUI design).
///
/// A file past them fails with [`ImageError::TooLarge`]. An SVG has no
/// pixels of its own, so it is drawn smaller instead.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Limits;

impl Limits {
    /// The most bytes a file may have.
    pub const FILE_BYTES: usize = 256 << 20;
    /// The most pixels a still picture may have: 256 MiB decoded.
    pub const PIXELS: u64 = 64 << 20;
    /// The most pixels an animation's canvas may have, as each frame
    /// ahead is a picture of that size. A larger animation within
    /// [`Limits::PIXELS`] shows its first frame as a still picture.
    pub const ANIMATION_PIXELS: u64 = 16 << 20;
    /// The most bytes a color profile may have; a larger one is dropped
    /// and the picture drawn as sRGB.
    pub const PROFILE_BYTES: usize = 4 << 20;
}

/// The file formats DukUI reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// PNG, with APNG's animation.
    Png,
    /// JPEG, baseline and progressive.
    Jpeg,
    /// GIF, with its animation.
    Gif,
    /// WebP, lossy and lossless, with its animation.
    WebP,
    /// SVG, drawn without scripts, animation or outside files.
    Svg,
    /// TIFF, its first page.
    Tiff,
    /// Windows' bitmap.
    Bmp,
    /// Windows' icon or cursor, which holds a picture in several sizes; its
    /// size is the largest of them.
    Ico,
    /// QOI, "Quite OK Image".
    Qoi,
}

/// What a file says about its picture before any pixel is decoded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    format: Format,
    width: u16,
    height: u16,
    animated: bool,
}

impl Header {
    /// The header of a still picture of `width` by `height` that is drawn
    /// and comes from no file, as a page is before it is printed.
    #[must_use]
    pub fn still(width: u16, height: u16) -> Header {
        Header { format: Format::Png, width: width.max(1), height: height.max(1), animated: false }
    }

    /// The file's format.
    #[must_use]
    pub fn format(&self) -> Format {
        self.format
    }

    /// The upright width in pixels; for an SVG, the width it asks for,
    /// within [`Limits`].
    #[must_use]
    pub fn width(&self) -> u16 {
        self.width
    }

    /// The upright height in pixels, as [`Header::width`].
    #[must_use]
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Whether the file holds more than one frame to play, on a canvas
    /// within [`Limits::ANIMATION_PIXELS`]; a larger animation is shown as
    /// its first frame.
    #[must_use]
    pub fn animated(&self) -> bool {
        self.animated
    }

    /// The size [`Image::decode_within`] gives this picture for a box of
    /// `width` by `height`.
    #[must_use]
    pub fn size_within(&self, width: u16, height: u16) -> (u16, u16) {
        let within = (width.max(1), height.max(1));
        let own = (usize::from(self.width), usize::from(self.height));
        let size = fit(own.0, own.1, within, self.format == Format::Svg);
        if self.format == Format::Svg {
            // The limits hold for an SVG drawn larger, as for its own size.
            return svg_size(f32::from(size.0), f32::from(size.1), None);
        }
        size
    }
}

/// Reads the header of the picture file `bytes`.
///
/// # Errors
///
/// [`ImageError::Unknown`] where `bytes` is no format DukUI reads,
/// [`ImageError::ExtraCodecs`] where it is one that needs extra codecs,
/// [`ImageError::Damaged`] where its header cannot be read and
/// [`ImageError::TooLarge`] where it is past [`Limits`].
pub fn probe(bytes: &[u8]) -> Result<Header, ImageError> {
    let format = sniff(bytes)?;
    let (width, height, animated) = match format {
        Format::Png => {
            let reader = png_reader(Cursor::new(bytes))?;
            let info = reader.info();
            let orientation = info.exif_metadata.as_deref().map(exif::orientation);
            let (width, height) = checked(info.width, info.height, Limits::PIXELS)?;
            let animated = info.animation_control.is_some_and(|control| control.num_frames > 1)
                && plays(width, height);
            let (width, height) =
                orientation.unwrap_or(Orientation::Upright).upright(width, height);
            (width, height, animated)
        }
        Format::Jpeg => {
            let mut decoder = jpeg_decoder(bytes);
            decoder.decode_headers().map_err(|_| ImageError::Damaged)?;
            let info = decoder.info().ok_or(ImageError::Damaged)?;
            let (width, height) =
                checked(u32::from(info.width), u32::from(info.height), Limits::PIXELS)?;
            let orientation = decoder.exif().map_or(Orientation::Upright, |e| exif::orientation(e));
            let (width, height) = orientation.upright(width, height);
            (width, height, false)
        }
        Format::Gif => {
            let (mut options, (width, height)) = gif_options(bytes, Limits::PIXELS)?;
            options.skip_frame_decoding(true);
            let mut decoder =
                options.read_info(Cursor::new(bytes)).map_err(|error| gif_error(&error))?;
            // Only the frames' headers are read: the decoder reserves room
            // for a frame's compressed data by the size its header claims,
            // outside the memory limit, so a frame past the still
            // picture's limit is refused before any of it is read.
            let mut frames = 0;
            while frames < 2 {
                let Some(frame) = decoder.next_frame_info().map_err(|error| gif_error(&error))?
                else {
                    break;
                };
                if u64::from(frame.width) * u64::from(frame.height) > Limits::PIXELS {
                    return Err(ImageError::TooLarge);
                }
                frames += 1;
            }
            if frames == 0 {
                return Err(ImageError::Damaged);
            }
            (width, height, frames > 1 && plays(width, height))
        }
        Format::WebP => {
            let mut decoder = webp::decoder(Cursor::new(bytes))?;
            let (width, height) = decoder.dimensions();
            let (width, height) = checked(width, height, Limits::PIXELS)?;
            let animated =
                decoder.is_animated() && decoder.num_frames() > 1 && plays(width, height);
            let orientation = webp_orientation(&mut decoder, bytes.len());
            let (width, height) = orientation.upright(width, height);
            (width, height, animated)
        }
        Format::Svg => {
            let size = unless_it_panics(|| Ok(svg_tree(bytes)?.size()))?;
            let (width, height) = svg_size(size.width(), size.height(), None);
            (width, height, false)
        }
        Format::Tiff => still(tiff_file::size(Cursor::new(bytes))?),
        Format::Bmp => still(bmp::size(bytes)?),
        Format::Ico => still(ico::size(bytes)?),
        Format::Qoi => still(qoi::size(bytes)?),
    };
    Ok(Header { format, width, height, animated })
}

/// Reads the header of the TIFF file `file`, as [`probe`] does, without
/// holding the file.
///
/// # Errors
///
/// As [`probe`].
pub fn probe_tiff(file: impl Read + Seek) -> Result<Header, ImageError> {
    let (width, height) = tiff_file::size(file)?;
    Ok(Header { format: Format::Tiff, width, height, animated: false })
}

/// A header's size and whether it moves, of a format that never does.
fn still((width, height): (u16, u16)) -> (u16, u16, bool) {
    (width, height, false)
}

impl Image {
    /// Decodes the picture file `bytes` at its own size, upright; for an
    /// animation, its first frame.
    ///
    /// # Errors
    ///
    /// As [`probe`].
    pub fn decode(bytes: &[u8]) -> Result<Image, ImageError> {
        decode(bytes, None)
    }

    /// Decodes the picture file `bytes` as [`Image::decode`] does, at the
    /// largest size within `width` by `height` that keeps its shape. A
    /// raster picture is never made larger than its own size; an SVG is
    /// drawn at the size asked for.
    ///
    /// # Errors
    ///
    /// As [`probe`].
    pub fn decode_within(bytes: &[u8], width: u16, height: u16) -> Result<Image, ImageError> {
        decode(bytes, Some((width.max(1), height.max(1))))
    }

    /// The picture of `width` by `height` pixels that `rgba` holds, straight
    /// alpha and row after row, at the size [`Image::decode_within`] would
    /// give it: what another crate decoded, shrunk without being copied
    /// first.
    ///
    /// # Errors
    ///
    /// [`ImageError::Empty`] where a side is 0, and [`ImageError::Length`]
    /// where `rgba` is not 4 bytes a pixel.
    pub fn from_rgba_within(
        width: u16,
        height: u16,
        rgba: Vec<u8>,
        within: (u16, u16),
    ) -> Result<Image, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::Empty);
        }
        let (width, height) = (usize::from(width), usize::from(height));
        let expected = width * height * 4;
        if rgba.len() != expected {
            return Err(ImageError::Length { expected, actual: rgba.len() });
        }
        let pixels = Pixels { width, height, bytes: rgba };
        let orientation = Orientation::Upright;
        let decoded =
            Decoded { pixels, alpha: Alpha::Straight, orientation, profile: Profile::Srgb };
        decoded.into_image(Some((within.0.max(1), within.1.max(1))))
    }

    /// Decodes the TIFF file `file` as [`Image::decode_within`] does, a strip
    /// or tile at a time, so that a file larger than memory can be shown. No
    /// more than `room` bytes are taken for the pixels at their own size and
    /// for what is read at once.
    ///
    /// # Errors
    ///
    /// As [`probe`], with [`ImageError::TooLarge`] for a file that needs more
    /// than `room`.
    pub fn decode_tiff_within(
        file: impl Read + Seek,
        width: u16,
        height: u16,
        room: usize,
    ) -> Result<Image, ImageError> {
        tiff_file::decode(file, room)?.into_image(Some((width.max(1), height.max(1))))
    }
}

/// A decoded picture before it is shrunk and turned upright.
pub(super) struct Decoded {
    pub(super) pixels: Pixels,
    pub(super) alpha: Alpha,
    pub(super) orientation: Orientation,
    pub(super) profile: Profile,
}

impl Decoded {
    /// The picture, upright, within `within` as [`Image::decode_within`]
    /// says.
    pub(super) fn into_image(self, within: Option<(u16, u16)>) -> Result<Image, ImageError> {
        let (width, height) = (self.pixels.width, self.pixels.height);
        let pixels = match within {
            Some(within) => {
                let (upright_width, upright_height) = self.orientation.upright(width, height);
                let (fit_width, fit_height) = fit(upright_width, upright_height, within, false);
                let (stored_width, stored_height) =
                    self.orientation.upright(usize::from(fit_width), usize::from(fit_height));
                self.pixels.shrunk(stored_width, stored_height)
            }
            None => self.pixels,
        };
        let Pixels { width, height, bytes } = pixels.oriented(self.orientation);
        let width = u16::try_from(width).map_err(|_| ImageError::TooLarge)?;
        let height = u16::try_from(height).map_err(|_| ImageError::TooLarge)?;
        Ok(Image::new(width, height, bytes, self.alpha)?.with_profile(self.profile))
    }
}

pub(super) fn decode(bytes: &[u8], within: Option<(u16, u16)>) -> Result<Image, ImageError> {
    let decoded = match sniff(bytes)? {
        Format::Png => decode_png(bytes)?,
        Format::Jpeg => decode_jpeg(bytes)?,
        Format::Gif => {
            // One picture, so the still picture's limit holds.
            let mut frames = super::Frames::within_limit(Arc::from(bytes), within, Limits::PIXELS)?;
            return frames.next().ok_or(ImageError::Damaged)?.map(|frame| frame.image().clone());
        }
        Format::WebP => decode_webp(bytes)?,
        Format::Svg => return unless_it_panics(|| decode_svg(bytes, within)),
        // The caller holds the file and the limits bound the pixels.
        Format::Tiff => tiff_file::decode(Cursor::new(bytes), usize::MAX)?,
        Format::Bmp => bmp::decode(bytes)?,
        Format::Ico => ico::decode(bytes, within)?,
        Format::Qoi => qoi::decode(bytes)?,
    };
    decoded.into_image(within)
}

/// The format of `bytes`, by its signature.
pub(super) fn sniff(bytes: &[u8]) -> Result<Format, ImageError> {
    if bytes.len() > Limits::FILE_BYTES {
        return Err(ImageError::TooLarge);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(Format::Png);
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(Format::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok(Format::Gif);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Ok(Format::WebP);
    }
    if tiff_file::is_one(bytes) {
        return Ok(Format::Tiff);
    }
    if bytes.starts_with(b"qoif") {
        return Ok(Format::Qoi);
    }
    if bmp::is_one(bytes) {
        return Ok(Format::Bmp);
    }
    if ico::is_one(bytes) {
        return Ok(Format::Ico);
    }
    if needs_extra_codecs(bytes) {
        return Err(ImageError::ExtraCodecs);
    }
    if looks_like_svg(bytes) {
        return Ok(Format::Svg);
    }
    Err(ImageError::Unknown)
}

/// Whether `bytes` is AVIF, HEIF or JPEG XL, which the extra codecs read.
fn needs_extra_codecs(bytes: &[u8]) -> bool {
    const BRANDS: [&[u8; 4]; 7] = [b"avif", b"avis", b"heic", b"heix", b"hevc", b"mif1", b"msf1"];
    let iso_media = bytes.get(4..8) == Some(b"ftyp")
        && bytes.get(8..12).is_some_and(|brand| BRANDS.iter().any(|known| brand == *known));
    let jpeg_xl =
        bytes.starts_with(&[0xff, 0x0a]) || bytes.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n");
    iso_media || jpeg_xl
}

/// Whether `bytes` reads as SVG: markup that opens an `svg` element near
/// its start.
fn looks_like_svg(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = text.trim_ascii_start();
    let start = &text[..text.len().min(4096)];
    text.first() == Some(&b'<') && start.windows(4).any(|window| window == b"<svg")
}

/// Whether an animation of `width` by `height` plays, rather than showing
/// its first frame as a still picture.
fn plays(width: u16, height: u16) -> bool {
    u64::from(width) * u64::from(height) <= Limits::ANIMATION_PIXELS
}

/// The options that read the GIF `bytes`, and its canvas, refused where
/// the canvas is past `pixels` before the decoder reads on. No frame is
/// given more memory than the canvas takes, or than a profile where that
/// is more.
pub(super) fn gif_options(
    bytes: &[u8],
    pixels: u64,
) -> Result<(gif::DecodeOptions, (u16, u16)), ImageError> {
    // The logical screen's size follows the six-byte signature.
    let side = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let (width, height) = side(6).zip(side(8)).ok_or(ImageError::Damaged)?;
    let (width, height) = checked(u32::from(width), u32::from(height), pixels)?;
    let canvas = u64::from(width) * u64::from(height) * 4;
    let profile = u64::try_from(Limits::PROFILE_BYTES).unwrap_or(u64::MAX);
    let limit = NonZeroU64::new(canvas.max(profile)).unwrap_or(NonZeroU64::MIN);
    let mut options = gif::DecodeOptions::new();
    options.set_memory_limit(gif::MemoryLimit::Bytes(limit));
    Ok((options, (width, height)))
}

/// `width` by `height` as a picture's sides, or [`ImageError::TooLarge`]
/// where a side passes 65,535 or the picture passes `pixels`.
pub(super) fn checked(width: u32, height: u32, pixels: u64) -> Result<(u16, u16), ImageError> {
    if width == 0 || height == 0 {
        return Err(ImageError::Damaged);
    }
    let sides = u16::try_from(width).ok().zip(u16::try_from(height).ok());
    match sides {
        Some(sides) if u64::from(width) * u64::from(height) <= pixels => Ok(sides),
        _ => Err(ImageError::TooLarge),
    }
}

/// The largest size within `within` with the shape of `width` by
/// `height`, at least 1 pixel a side; no larger than that size unless
/// `grow`.
pub(super) fn fit(width: usize, height: usize, within: (u16, u16), grow: bool) -> (u16, u16) {
    // Exact in f64, as every side is at most 65,535.
    #[expect(clippy::cast_precision_loss, reason = "see above")]
    let (width, height) = (width.max(1) as f64, height.max(1) as f64);
    let scale = (f64::from(within.0) / width).min(f64::from(within.1) / height);
    let scale = if grow { scale } else { scale.min(1.0) };
    let side = |length: f64| {
        // Clamped to a side's range first, so the cast cannot truncate.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
        let side = (length * scale).round().clamp(1.0, f64::from(u16::MAX)) as u16;
        side
    };
    (side(width), side(height))
}

/// The ICC profile `bytes` as a picture's profile; sRGB where it is
/// larger than [`Limits::PROFILE_BYTES`].
pub(super) fn icc(bytes: Option<&[u8]>) -> Profile {
    match bytes {
        Some(bytes) if !bytes.is_empty() && bytes.len() <= Limits::PROFILE_BYTES => {
            Profile::Icc(Arc::from(bytes))
        }
        _ => Profile::Srgb,
    }
}

/// A reader of the PNG `file`, refused where its size is past
/// [`Limits::PIXELS`] before the reader reads further than the header.
/// It skips the ICC profile, which [`png_profile`] reads under a budget of
/// its own.
pub(super) fn png_reader<T: AsRef<[u8]>>(
    file: Cursor<T>,
) -> Result<png::Reader<Cursor<T>>, ImageError> {
    // IHDR is the first chunk, so the size is at a fixed place.
    let size = |at: usize| {
        let bytes = file.get_ref().as_ref().get(at..at + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    let (width, height) = size(16).zip(size(20)).ok_or(ImageError::Damaged)?;
    checked(width, height, Limits::PIXELS)?;
    let mut decoder = png::Decoder::new(file);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    decoder.read_info().map_err(|error| png_error(&error))
}

pub(super) fn png_error(error: &png::DecodingError) -> ImageError {
    match error {
        png::DecodingError::LimitsExceeded => ImageError::TooLarge,
        _ => ImageError::Damaged,
    }
}

/// What the reader of a PNG's ICC profile may allocate: the profile, its
/// compressed bytes and a row. A profile that inflates past it, as a
/// small chunk can, is dropped before it is whole.
const PNG_PROFILE_BUDGET: usize = 2 * Limits::PROFILE_BYTES + (1 << 20);

/// The profile of the PNG `bytes`, whose header `info` gives: its CICP
/// tag, which takes precedence, or its ICC profile.
pub(super) fn png_profile(bytes: &[u8], info: &png::Info<'_>) -> Profile {
    if let Some(cicp) = &info.coding_independent_code_points {
        return Profile::Cicp {
            primaries: cicp.color_primaries,
            transfer: cicp.transfer_function,
            matrix: cicp.matrix_coefficients,
            full_range: cicp.is_video_full_range_image,
        };
    }
    // Read again to the first frame, inflating the profile under its own
    // budget rather than the decoder's.
    let limits = png::Limits { bytes: PNG_PROFILE_BUDGET };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_ignore_text_chunk(true);
    match decoder.read_info() {
        Ok(reader) => icc(reader.info().icc_profile.as_deref()),
        Err(_) => Profile::Srgb,
    }
}

/// A PNG frame's rows, `stride` bytes apart, as RGBA.
pub(super) fn png_rgba(
    data: &[u8],
    color: png::ColorType,
    width: usize,
    height: usize,
    stride: usize,
) -> Vec<u8> {
    let samples = color.samples();
    let mut out = Vec::with_capacity(width * height * 4);
    for row in data.chunks(stride).take(height) {
        for pixel in row.chunks_exact(samples).take(width) {
            out.extend_from_slice(&match *pixel {
                [gray] => [gray, gray, gray, 255],
                [gray, alpha] => [gray, gray, gray, alpha],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => [0; 4],
            });
        }
    }
    out
}

/// The decoded rows `buffer`, `samples` bytes a pixel and `stride` bytes
/// apart, as RGBA in the same buffer, so a picture is never held twice.
fn into_rgba(
    mut buffer: Vec<u8>,
    samples: usize,
    width: usize,
    height: usize,
    stride: usize,
) -> Result<Vec<u8>, ImageError> {
    let row = width * 4;
    let size = row * height;
    if !(1..=4).contains(&samples) || stride < width * samples || buffer.len() < stride * height {
        return Err(ImageError::Damaged);
    }
    if buffer.len() < size {
        buffer.resize(size, 0);
    }
    // From the last pixel back: each pixel's RGBA place is at or after its
    // own, so it is read before anything is written over it.
    for y in (0..height).rev() {
        for x in (0..width).rev() {
            let from = y * stride + x * samples;
            let pixel = match buffer[from..from + samples] {
                [gray] => [gray, gray, gray, 255],
                [gray, alpha] => [gray, gray, gray, alpha],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => [0; 4],
            };
            let to = y * row + x * 4;
            buffer[to..to + 4].copy_from_slice(&pixel);
        }
    }
    buffer.truncate(size);
    Ok(buffer)
}

pub(super) fn decode_png(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let mut reader = png_reader(Cursor::new(bytes))?;
    let info = reader.info();
    let (width, height) = checked(info.width, info.height, Limits::PIXELS)?;
    let orientation = info.exif_metadata.as_deref().map_or(Orientation::Upright, exif::orientation);
    let profile = png_profile(bytes, info);
    let size = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer).map_err(|error| png_error(&error))?;
    let (width, height) = (usize::from(width), usize::from(height));
    let samples = frame.color_type.samples();
    let bytes = into_rgba(buffer, samples, width, height, frame.line_size)?;
    let pixels = Pixels { width, height, bytes };
    Ok(Decoded { pixels, alpha: Alpha::Straight, orientation, profile })
}

fn jpeg_decoder(
    bytes: &[u8],
) -> zune_jpeg::JpegDecoder<zune_jpeg::zune_core::bytestream::ZCursor<&[u8]>> {
    let options = zune_jpeg::zune_core::options::DecoderOptions::default()
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX))
        .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA);
    zune_jpeg::JpegDecoder::new_with_options(
        zune_jpeg::zune_core::bytestream::ZCursor::new(bytes),
        options,
    )
}

fn decode_jpeg(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let mut decoder = jpeg_decoder(bytes);
    decoder.decode_headers().map_err(|_| ImageError::Damaged)?;
    let info = decoder.info().ok_or(ImageError::Damaged)?;
    let (width, height) = checked(u32::from(info.width), u32::from(info.height), Limits::PIXELS)?;
    let orientation = decoder.exif().map_or(Orientation::Upright, |e| exif::orientation(e));
    let profile = icc(decoder.icc_profile().as_deref());
    let (width, height) = (usize::from(width), usize::from(height));
    let mut bytes = vec![0; width * height * 4];
    decoder.decode_into(&mut bytes).map_err(|_| ImageError::Damaged)?;
    let pixels = Pixels { width, height, bytes };
    Ok(Decoded { pixels, alpha: Alpha::Straight, orientation, profile })
}

pub(super) fn gif_error(error: &gif::DecodingError) -> ImageError {
    match error {
        // A frame past the memory limit reads as out of memory.
        gif::DecodingError::MemoryLimit | gif::DecodingError::OutOfMemory => ImageError::TooLarge,
        _ => ImageError::Damaged,
    }
}

pub(super) use webp::decoder as webp_decoder;

pub(super) fn webp_error(error: &image_webp::DecodingError) -> ImageError {
    match error {
        image_webp::DecodingError::ImageTooLarge
        | image_webp::DecodingError::MemoryLimitExceeded => ImageError::TooLarge,
        _ => ImageError::Damaged,
    }
}

/// The orientation of a WebP file of `length` bytes, from its Exif.
pub(super) fn webp_orientation<R: BufRead + Seek>(
    decoder: &mut image_webp::WebPDecoder<R>,
    length: usize,
) -> Orientation {
    webp::exif(decoder, length).map_or(Orientation::Upright, |e| exif::orientation(&e))
}

/// The profile of a WebP file of `length` bytes.
pub(super) fn webp_profile<R: BufRead + Seek>(
    decoder: &mut image_webp::WebPDecoder<R>,
    length: usize,
) -> Profile {
    icc(webp::icc(decoder, length).as_deref())
}

/// A WebP frame's bytes as RGBA.
pub(super) fn webp_rgba(buffer: Vec<u8>, has_alpha: bool) -> Vec<u8> {
    if has_alpha {
        return buffer;
    }
    buffer.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect()
}

fn decode_webp(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let mut decoder = webp::decoder(Cursor::new(bytes))?;
    let (width, height) = decoder.dimensions();
    let (width, height) = checked(width, height, Limits::PIXELS)?;
    let orientation = webp_orientation(&mut decoder, bytes.len());
    let profile = webp_profile(&mut decoder, bytes.len());
    let size = decoder.output_buffer_size().ok_or(ImageError::TooLarge)?;
    let mut buffer = vec![0; size];
    decoder.read_image(&mut buffer).map_err(|error| webp_error(&error))?;
    let (width, height) = (usize::from(width), usize::from(height));
    let samples = if decoder.has_alpha() { 4 } else { 3 };
    let bytes = into_rgba(buffer, samples, width, height, width * samples)?;
    let pixels = Pixels { width, height, bytes };
    Ok(Decoded { pixels, alpha: Alpha::Straight, orientation, profile })
}

/// How deep an SVG's elements may nest: far more than drawings use, and
/// few enough that drawing them fits a pool thread's stack.
const SVG_DEPTH: u32 = 128;

/// The SVG `bytes` read with no file, link or embedded picture followed,
/// refused where its entities expand past [`svg::ENTITY_BYTES`] or its
/// elements, those drawn through a reference among them, are more than a
/// million.
fn svg_tree(bytes: &[u8]) -> Result<usvg::Tree, ImageError> {
    if !svg::bounded(bytes) {
        return Err(ImageError::TooLarge);
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        max_depth: SVG_DEPTH,
        ..usvg::Options::default()
    };
    usvg::Tree::from_data(bytes, &options).map_err(|error| match error {
        usvg::Error::ElementsLimitReached
        | usvg::Error::ParsingFailed(usvg::roxmltree::Error::NodesLimitReached) => {
            ImageError::TooLarge
        }
        _ => ImageError::Damaged,
    })
}

/// The size an SVG of `width` by `height` is drawn at: within `within`
/// where given, and within [`Limits`] always.
fn svg_size(width: f32, height: f32, within: Option<(u16, u16)>) -> (u16, u16) {
    // The SVG's own size, rounded up, as the size a raster picture has.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let own = |side: f32| f64::from(side).ceil().clamp(1.0, f64::from(u16::MAX)) as usize;
    let (width, height) = (own(width), own(height));
    let (width, height) = match within {
        Some(within) => fit(width, height, within, true),
        None => fit(width, height, (u16::MAX, u16::MAX), false),
    };
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= Limits::PIXELS {
        return (width, height);
    }
    // Exact for any size of 65,535 a side.
    #[expect(clippy::cast_precision_loss, reason = "see above")]
    let shrink = (Limits::PIXELS as f64 / pixels as f64).sqrt();
    let side = |length: u16| {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let side = (f64::from(length) * shrink).floor().max(1.0) as u16;
        side
    };
    (side(width), side(height))
}

/// What `work` makes of an SVG, which is damaged where the crates that read
/// and draw it panic, as they do for a few shapes and filters of extreme
/// sizes.
fn unless_it_panics<T>(work: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(ImageError::Damaged))
}

fn decode_svg(bytes: &[u8], within: Option<(u16, u16)>) -> Result<Image, ImageError> {
    let tree = svg_tree(bytes)?;
    let size = tree.size();
    let (width, height) = svg_size(size.width(), size.height(), within);
    let scale = resvg::tiny_skia::Transform::from_scale(
        f32::from(width) / size.width(),
        f32::from(height) / size.height(),
    );
    if !svg::affordable(&tree, scale, width, height) {
        return Err(ImageError::TooLarge);
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(u32::from(width), u32::from(height))
        .ok_or(ImageError::TooLarge)?;
    resvg::render(&tree, scale, &mut pixmap.as_mut());
    Image::new(width, height, pixmap.take(), Alpha::Premultiplied)
}

#[cfg(test)]
mod tests;
