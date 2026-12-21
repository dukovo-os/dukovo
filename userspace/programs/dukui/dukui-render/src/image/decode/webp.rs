// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The checks a WebP file passes before `image-webp` decodes it.
//!
//! `image-webp` checks an extended file's canvas, but sizes the buffers of
//! a lossy frame from that frame's own header, and reads a metadata chunk
//! into a buffer of the length the chunk claims. So every image chunk's
//! header is compared here with the canvas or the frame it fills, walking
//! the chunks as `image-webp` does, and metadata is read only within the
//! file and under its own cap. When a WebP that other programs show is
//! refused as damaged, look at [`check_frames`] first.

use std::io::{BufRead, Cursor, Seek};

use image_webp::WebPDecoder;

use crate::image::ImageError;

/// The most bytes of Exif a WebP's orientation is read from; larger Exif
/// reads as absent.
pub(super) const EXIF_BYTES: usize = 64 << 10;

/// A chunk of a RIFF file: its kind, the length it claims, and as much of
/// its payload as the file holds.
struct Chunk<'a> {
    kind: [u8; 4],
    length: u32,
    payload: &'a [u8],
}

/// The chunk whose header starts at `at` in `bytes`.
fn chunk(bytes: &[u8], at: usize) -> Option<Chunk<'_>> {
    let header = bytes.get(at..at.checked_add(8)?)?;
    let kind = header[..4].try_into().ok()?;
    let length = u32::from_le_bytes(header[4..].try_into().ok()?);
    let start = at + 8;
    let end = start.saturating_add(usize::try_from(length).unwrap_or(usize::MAX)).min(bytes.len());
    Some(Chunk { kind, length, payload: &bytes[start..end] })
}

/// The bytes from a chunk's header to the next chunk's, padded to an even
/// length as `image-webp` pads it.
fn padded(length: u32) -> usize {
    let padded = length.saturating_add(length & 1);
    8 + usize::try_from(padded).unwrap_or(usize::MAX)
}

fn u24(bytes: &[u8]) -> u32 {
    u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16
}

/// The size a lossy frame's header claims, where the header is whole;
/// a frame whose header is cut short fails before it is decoded.
fn lossy_size(payload: &[u8]) -> Option<(u32, u32)> {
    let header = payload.get(..10)?;
    if header[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let side = |at: usize| u32::from(u16::from_le_bytes([header[at], header[at + 1]]) & 0x3fff);
    Some((side(6), side(8)))
}

/// The size a lossless frame's header claims, where the header is whole.
fn lossless_size(payload: &[u8]) -> Option<(u32, u32)> {
    let header = payload.get(..5)?;
    if header[0] != 0x2f {
        return None;
    }
    let bits = u32::from_le_bytes(header[1..5].try_into().ok()?);
    Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
}

/// Whether the image chunk `chunk` holds a picture of `size`, or one whose
/// header is cut short, which `image-webp` refuses before it decodes it.
fn fills(chunk: &Chunk<'_>, size: (u32, u32), lossy: bool) -> Result<(), ImageError> {
    let claimed = if lossy { lossy_size(chunk.payload) } else { lossless_size(chunk.payload) };
    match claimed {
        Some(claimed) if claimed != size => Err(ImageError::Damaged),
        _ => Ok(()),
    }
}

/// Checks that each image chunk of the WebP `bytes` claims the size of
/// the canvas or the frame it fills. A simple file's size is its one
/// frame's, so only an extended file has anything to check.
///
/// # Errors
///
/// [`ImageError::Damaged`] for a frame of another size than its place.
pub(super) fn check_frames(bytes: &[u8]) -> Result<(), ImageError> {
    let Some(extended) = chunk(bytes, 12).filter(|chunk| &chunk.kind == b"VP8X") else {
        return Ok(());
    };
    let header = extended.payload.get(..10).ok_or(ImageError::Damaged)?;
    let canvas = (u24(&header[4..7]) + 1, u24(&header[7..10]) + 1);
    // The still picture is the first image chunk after the extended header;
    // each is checked, as a file holds only one.
    let mut at = 12 + padded(extended.length);
    let mut first_frame = None;
    while let Some(found) = chunk(bytes, at) {
        match &found.kind {
            b"VP8 " => fills(&found, canvas, true)?,
            b"VP8L" => fills(&found, canvas, false)?,
            b"ANMF" => {
                first_frame.get_or_insert(at);
            }
            _ => {}
        }
        at = at.saturating_add(padded(found.length));
    }
    // `image-webp` reads an animation's frames from the first, each
    // starting where the last one's claimed length ends, without padding;
    // so the frames are checked at those places.
    let Some(mut at) = first_frame else { return Ok(()) };
    while let Some(frame) = chunk(bytes, at).filter(|chunk| &chunk.kind == b"ANMF") {
        check_frame(bytes, at, &frame, canvas)?;
        at = at
            .saturating_add(8)
            .saturating_add(usize::try_from(frame.length).unwrap_or(usize::MAX));
    }
    Ok(())
}

/// Checks the frame `frame`, whose header starts at `at`, against its own
/// rectangle within `canvas`.
fn check_frame(
    bytes: &[u8],
    at: usize,
    frame: &Chunk<'_>,
    canvas: (u32, u32),
) -> Result<(), ImageError> {
    let Some(header) = frame.payload.get(..16) else { return Ok(()) };
    let (x, y) = (u24(&header[0..3]) * 2, u24(&header[3..6]) * 2);
    let size = (u24(&header[6..9]) + 1, u24(&header[9..12]) + 1);
    if x + size.0 > canvas.0 || y + size.1 > canvas.1 {
        return Err(ImageError::Damaged);
    }
    // The frame's image chunk follows its 16 bytes; alpha, where there is
    // some, comes first, and the lossy chunk after it whatever its kind.
    let image_at = at.saturating_add(8 + 16);
    let Some(image) = chunk(bytes, image_at) else { return Ok(()) };
    match &image.kind {
        b"VP8L" => fills(&image, size, false),
        b"ALPH" => match chunk(bytes, image_at.saturating_add(padded(image.length))) {
            Some(lossy) => fills(&lossy, size, true),
            None => Ok(()),
        },
        _ => fills(&image, size, true),
    }
}

/// A WebP decoder of `file`, its frames checked against their places, and
/// its metadata read only through [`exif`] and [`icc`].
pub(in crate::image) fn decoder<T: AsRef<[u8]>>(
    file: Cursor<T>,
) -> Result<WebPDecoder<Cursor<T>>, ImageError> {
    check_frames(file.get_ref().as_ref())?;
    let mut decoder = WebPDecoder::new(file).map_err(|error| super::webp_error(&error))?;
    // `image-webp` reads a metadata chunk into a buffer of the length it
    // claims, up to this limit; none is read without its own cap.
    decoder.set_memory_limit(0);
    Ok(decoder)
}

/// The metadata chunk `read` gives, read only where it is within the
/// file of `length` bytes and `cap`.
fn metadata<R: BufRead + Seek>(
    decoder: &mut WebPDecoder<R>,
    length: usize,
    cap: usize,
    read: impl FnOnce(&mut WebPDecoder<R>) -> Result<Option<Vec<u8>>, image_webp::DecodingError>,
) -> Option<Vec<u8>> {
    decoder.set_memory_limit(cap.min(length));
    let chunk = read(decoder).ok().flatten();
    decoder.set_memory_limit(0);
    chunk
}

/// The Exif of a WebP file of `length` bytes, where it has at most
/// [`EXIF_BYTES`].
pub(super) fn exif<R: BufRead + Seek>(
    decoder: &mut WebPDecoder<R>,
    length: usize,
) -> Option<Vec<u8>> {
    metadata(decoder, length, EXIF_BYTES, WebPDecoder::exif_metadata)
}

/// The ICC profile of a WebP file of `length` bytes, where it has at
/// most [`Limits::PROFILE_BYTES`](super::Limits::PROFILE_BYTES).
pub(super) fn icc<R: BufRead + Seek>(
    decoder: &mut WebPDecoder<R>,
    length: usize,
) -> Option<Vec<u8>> {
    metadata(decoder, length, super::Limits::PROFILE_BYTES, WebPDecoder::icc_profile)
}
