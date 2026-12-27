// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows' bitmaps: a BMP file, and the same without the file's header as
//! an ICO holds it (a "DIB"), as Microsoft's description of
//! `BITMAPCOREHEADER`, `BITMAPINFOHEADER`, `BITMAPV4HEADER` and
//! `BITMAPV5HEADER` has them.
//!
//! Pixels have 1, 4, 8, 16, 24 or 32 bits, by a table of colors or by bit
//! fields, and the first two may be run-length coded. Every number comes
//! from the file, so each is checked, the size against [`Limits`] before
//! the pixels are made.

use super::decode::{self, Decoded};
use super::scale::{Orientation, Pixels};
use super::{Alpha, ImageError, Limits, Profile};

/// The bytes of a BMP file's own header, before the DIB.
const FILE_HEADER: usize = 14;

/// The sizes of the DIB headers that are read: core, info, the two that
/// Adobe writes with masks, v4 and v5.
const HEADERS: [u32; 6] = [12, 40, 52, 56, 108, 124];

// How the pixels are stored.
const PLAIN: u32 = 0;
const RUNS_8: u32 = 1;
const RUNS_4: u32 = 2;
const FIELDS: u32 = 3;
const FIELDS_AND_ALPHA: u32 = 6;

/// The kind of color space of a v5 header whose ICC profile is in the file.
const PROFILE_EMBEDDED: u32 = 0x4d42_4544;

/// The 16 bits that hold 5 bits a color.
const MASKS_16: [u32; 4] = [0x7c00, 0x03e0, 0x001f, 0];
/// The 32 bits that hold 8 bits a color, and what may be alpha.
const MASKS_32: [u32; 4] = [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000];

/// What a DIB's header says.
struct Head {
    width: u16,
    height: u16,
    top_down: bool,
    bits: u16,
    compression: u32,
    /// Red, green, blue and alpha in a pixel of 16 or 32 bits.
    masks: [u32; 4],
    /// Where the table of colors begins, in the DIB.
    colors_at: usize,
    /// The bytes of one color in it.
    color_length: usize,
    /// How many colors it has.
    colors: usize,
}

/// The little-endian number at `at`.
pub(super) fn u16_at(bytes: &[u8], at: usize) -> Result<u16, ImageError> {
    let pair = bytes.get(at..at.saturating_add(2)).and_then(|pair| pair.try_into().ok());
    pair.map(u16::from_le_bytes).ok_or(ImageError::Damaged)
}

/// The little-endian number at `at`.
pub(super) fn u32_at(bytes: &[u8], at: usize) -> Result<u32, ImageError> {
    let four = bytes.get(at..at.saturating_add(4)).and_then(|four| four.try_into().ok());
    four.map(u32::from_le_bytes).ok_or(ImageError::Damaged)
}

/// Whether `bytes` begins as a BMP file does. "BM" alone begins many texts,
/// so the header after it must make sense too.
pub(super) fn is_one(bytes: &[u8]) -> bool {
    let header = u32_at(bytes, FILE_HEADER);
    let planes = header.and_then(|header| {
        let at = if header == 12 { 8 } else { 12 };
        u16_at(bytes, FILE_HEADER + at)
    });
    bytes.starts_with(b"BM")
        && u32_at(bytes, 6) == Ok(0)
        && header.is_ok_and(|header| HEADERS.contains(&header))
        && planes == Ok(1)
}

/// The header of the DIB `dib`, whose height counts a mask below the
/// picture too where `has_mask`.
fn head(dib: &[u8], has_mask: bool) -> Result<Head, ImageError> {
    let length = u32_at(dib, 0)?;
    if !HEADERS.contains(&length) {
        return Err(ImageError::Damaged);
    }
    let core = length == 12;
    let (width, height, bits, compression) = if core {
        let (width, height) = (u16_at(dib, 4)?, u16_at(dib, 6)?);
        (i32::from(width), i32::from(height), u16_at(dib, 10)?, PLAIN)
    } else {
        let width = u32_at(dib, 4)?.cast_signed();
        let height = u32_at(dib, 8)?.cast_signed();
        (width, height, u16_at(dib, 14)?, u32_at(dib, 16)?)
    };
    let top_down = height < 0;
    let height = height.unsigned_abs() / if has_mask { 2 } else { 1 };
    let width = u32::try_from(width).map_err(|_| ImageError::Damaged)?;
    let (width, height) = decode::checked(width, height, Limits::PIXELS)?;
    let is_known = match compression {
        PLAIN => matches!(bits, 1 | 4 | 8 | 16 | 24 | 32),
        RUNS_8 => bits == 8 && !top_down,
        RUNS_4 => bits == 4 && !top_down,
        FIELDS | FIELDS_AND_ALPHA => matches!(bits, 16 | 32),
        _ => false,
    };
    if !is_known {
        return Err(ImageError::Damaged);
    }
    let header = usize::try_from(length).map_err(|_| ImageError::Damaged)?;
    let mut masks = if bits == 16 { MASKS_16 } else { MASKS_32 };
    let mut colors_at = header;
    if matches!(compression, FIELDS | FIELDS_AND_ALPHA) {
        // An info header has its masks after it, the longer ones within.
        let count = if header >= 56 || compression == FIELDS_AND_ALPHA { 4 } else { 3 };
        masks = [0; 4];
        for (place, mask) in masks.iter_mut().take(count).enumerate() {
            *mask = u32_at(dib, 40 + place * 4)?;
        }
        if header == 40 {
            colors_at += count * 4;
        }
    }
    let used = if core { 0 } else { u32_at(dib, 32)? };
    let used = usize::try_from(used).unwrap_or(usize::MAX);
    let most = if bits <= 8 { 1 << bits } else { 0 };
    let colors = match used {
        // A table that a picture of many colors may carry, which is skipped.
        _ if bits > 8 => used.min(1 << 16),
        0 => most,
        _ => used.min(most),
    };
    let color_length = if core { 3 } else { 4 };
    Ok(Head { width, height, top_down, bits, compression, masks, colors_at, color_length, colors })
}

/// The size of the picture of the BMP file `bytes`.
pub(super) fn size(bytes: &[u8]) -> Result<(u16, u16), ImageError> {
    let head = head(bytes.get(FILE_HEADER..).ok_or(ImageError::Damaged)?, false)?;
    Ok((head.width, head.height))
}

/// The size of the picture of a DIB in an ICO.
pub(super) fn dib_size(dib: &[u8]) -> Result<(u16, u16, u16), ImageError> {
    let head = head(dib, true)?;
    Ok((head.width, head.height, head.bits))
}

/// The picture of the BMP file `bytes`.
pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let dib = bytes.get(FILE_HEADER..).ok_or(ImageError::Damaged)?;
    let mut head = head(dib, false)?;
    let at = usize::try_from(u32_at(bytes, 10)?).map_err(|_| ImageError::Damaged)?;
    let at = at.checked_sub(FILE_HEADER).ok_or(ImageError::Damaged)?;
    let room = at.checked_sub(head.colors_at).ok_or(ImageError::Damaged)?;
    // Some files have fewer colors than their header says.
    head.colors = head.colors.min(room / head.color_length);
    let pixels = pixels(dib, at, &head)?;
    Ok(decoded(pixels, profile(dib)?))
}

/// The picture of a DIB in an ICO: the pixels, then a mask of one bit a
/// pixel that says which are transparent.
pub(super) fn decode_dib(dib: &[u8]) -> Result<Decoded, ImageError> {
    let head = head(dib, true)?;
    // The head's numbers keep this far below what a `usize` holds.
    let at = head.colors_at + head.colors * head.color_length;
    let mut pixels = pixels(dib, at, &head)?;
    let has_alpha = head.bits == 32 && pixels.bytes.iter().skip(3).step_by(4).any(|&a| a != 255);
    // A picture with alpha of its own needs no mask.
    if !has_alpha {
        let (width, height) = (pixels.width, pixels.height);
        let mask_at = at.saturating_add(row_stride(&head).saturating_mul(height));
        let stride = width.div_ceil(32) * 4;
        for line in 0..height {
            let from = mask_at.saturating_add(line * stride);
            let mask = dib.get(from..from.saturating_add(width.div_ceil(8)));
            let mask = mask.ok_or(ImageError::Damaged)?;
            let y = if head.top_down { line } else { height - 1 - line };
            let row = &mut pixels.bytes[y * width * 4..][..width * 4];
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if mask[x / 8] & (0x80 >> (x % 8)) != 0 {
                    *pixel = [0; 4];
                }
            }
        }
    }
    Ok(decoded(pixels, Profile::Srgb))
}

fn decoded(pixels: Pixels, profile: Profile) -> Decoded {
    Decoded { pixels, alpha: Alpha::Straight, orientation: Orientation::Upright, profile }
}

/// The ICC profile that a v5 header may name, by its place from the
/// header's start.
fn profile(dib: &[u8]) -> Result<Profile, ImageError> {
    if u32_at(dib, 0)? != 124 || u32_at(dib, 56)? != PROFILE_EMBEDDED {
        return Ok(Profile::Srgb);
    }
    let at = usize::try_from(u32_at(dib, 112)?).map_err(|_| ImageError::Damaged)?;
    let length = usize::try_from(u32_at(dib, 116)?).map_err(|_| ImageError::Damaged)?;
    Ok(decode::icc(dib.get(at..at.saturating_add(length))))
}

/// The bytes from one row of plain pixels to the next: a multiple of four.
fn row_stride(head: &Head) -> usize {
    (usize::from(head.width) * usize::from(head.bits)).div_ceil(32) * 4
}

/// The table of colors, as opaque RGBA.
fn table(dib: &[u8], head: &Head) -> Vec<[u8; 4]> {
    let colors = dib.get(head.colors_at..).unwrap_or_default();
    let colors = colors.chunks_exact(head.color_length).take(head.colors.min(256));
    colors.map(|color| [color[2], color[1], color[0], 255]).collect()
}

/// The pixels of the DIB `dib`, whose first row is at `at`.
fn pixels(dib: &[u8], at: usize, head: &Head) -> Result<Pixels, ImageError> {
    let (width, height) = (usize::from(head.width), usize::from(head.height));
    let data = dib.get(at..).ok_or(ImageError::Damaged)?;
    let table = table(dib, head);
    let mut bytes = vec![0; width * height * 4];
    if matches!(head.compression, RUNS_4 | RUNS_8) {
        runs(data, head, &table, &mut bytes)?;
        return Ok(Pixels { width, height, bytes });
    }
    let stride = row_stride(head);
    let length = (width * usize::from(head.bits)).div_ceil(8);
    for line in 0..height {
        let from = line.saturating_mul(stride);
        let source = data.get(from..from.saturating_add(length)).ok_or(ImageError::Damaged)?;
        let y = if head.top_down { line } else { height - 1 - line };
        let row = &mut bytes[y * width * 4..][..width * 4];
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = plain_pixel(source, x, head, &table);
        }
    }
    // Most who write 32 bits without bit fields leave the fourth byte 0.
    if head.bits == 32
        && head.compression == PLAIN
        && bytes.iter().skip(3).step_by(4).all(|&a| a == 0)
    {
        bytes.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
    }
    Ok(Pixels { width, height, bytes })
}

/// Pixel `x` of the row `source`, which holds all the row's bytes.
fn plain_pixel(source: &[u8], x: usize, head: &Head, table: &[[u8; 4]]) -> [u8; 4] {
    let value = match head.bits {
        24 => return [source[x * 3 + 2], source[x * 3 + 1], source[x * 3], 255],
        32 => u32::from_le_bytes([
            source[x * 4],
            source[x * 4 + 1],
            source[x * 4 + 2],
            source[x * 4 + 3],
        ]),
        16 => u32::from(u16::from_le_bytes([source[x * 2], source[x * 2 + 1]])),
        bits => {
            let bits = usize::from(bits);
            let shift = 8 - bits - (x * bits) % 8;
            let index = (source[x * bits / 8] >> shift) & (0xff >> (8 - bits));
            return color(table, index);
        }
    };
    let [red, green, blue, alpha] = head.masks;
    let alpha = if alpha == 0 { 255 } else { field(value, alpha) };
    [field(value, red), field(value, green), field(value, blue), alpha]
}

/// Color `index` of the table; black past its end.
fn color(table: &[[u8; 4]], index: u8) -> [u8; 4] {
    table.get(usize::from(index)).copied().unwrap_or([0, 0, 0, 255])
}

/// The bits of `value` that `mask` names, scaled to a byte.
fn field(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let most = u64::from(mask >> shift);
    let part = u64::from((value & mask) >> shift);
    u8::try_from((part * 255 + most / 2) / most).unwrap_or(u8::MAX)
}

/// Reads the runs of RLE4 or RLE8 into `bytes`, rows from the bottom. What
/// they skip stays transparent. Each turn takes two bytes or more.
fn runs(data: &[u8], head: &Head, table: &[[u8; 4]], bytes: &mut [u8]) -> Result<(), ImageError> {
    let (width, height) = (usize::from(head.width), usize::from(head.height));
    let halves = head.compression == RUNS_4;
    // The index of the `place`th pixel that `byte` holds.
    let index = |byte: u8, place: usize| match halves {
        false => byte,
        true if place.is_multiple_of(2) => byte >> 4,
        true => byte & 0x0f,
    };
    let (mut x, mut y) = (0usize, 0usize);
    let mut put = |x: usize, y: usize, index: u8| {
        if x < width && y < height {
            let at = ((height - 1 - y) * width + x) * 4;
            bytes[at..at + 4].copy_from_slice(&color(table, index));
        }
    };
    let mut data = data;
    while let [count, value, rest @ ..] = data {
        data = rest;
        let count = usize::from(*count);
        match (count, usize::from(*value)) {
            (0, 0) => (x, y) = (0, y.saturating_add(1)),
            (0, 1) => return Ok(()),
            (0, 2) => {
                let [right, up, rest @ ..] = data else { break };
                data = rest;
                x = x.saturating_add(usize::from(*right));
                y = y.saturating_add(usize::from(*up));
            }
            // As many pixels as `length` says follow one by one.
            (0, length) => {
                let taken = if halves { length.div_ceil(2) } else { length };
                let part = data.get(..taken).ok_or(ImageError::Damaged)?;
                for place in 0..length {
                    let byte = part[if halves { place / 2 } else { place }];
                    put(x.saturating_add(place), y, index(byte, place));
                }
                x = x.saturating_add(length);
                data = data.get(taken + taken % 2..).unwrap_or_default();
            }
            (count, _) => {
                for place in 0..count {
                    put(x.saturating_add(place), y, index(*value, place));
                }
                x = x.saturating_add(count);
            }
        }
    }
    // Some writers leave out the end after the last row.
    if y >= height { Ok(()) } else { Err(ImageError::Damaged) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{Format, Image, ImageError, Profile, broken, probe};

    /// The DIB of a picture: an info header of `length` bytes, what follows
    /// it, and the rows.
    pub(crate) fn dib(
        length: u32,
        (width, height): (i32, i32),
        bits: u16,
        compression: u32,
        rest: &[u8],
    ) -> Vec<u8> {
        let mut out = length.to_le_bytes().to_vec();
        out.extend(width.to_le_bytes());
        out.extend(height.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend(compression.to_le_bytes());
        // The image's size, the resolution and the colors used.
        out.resize(40, 0);
        out.extend(rest);
        out
    }

    /// The BMP file of `dib`, whose rows begin at `at` within it.
    pub(crate) fn file(dib: &[u8], at: usize) -> Vec<u8> {
        let mut out = b"BM".to_vec();
        out.extend(u32::try_from(14 + dib.len()).unwrap().to_le_bytes());
        out.extend([0; 4]);
        out.extend(u32::try_from(14 + at).unwrap().to_le_bytes());
        out.extend(dib);
        out
    }

    fn rgba(file: &[u8]) -> Vec<u8> {
        Image::decode(file).unwrap().pixels.to_vec()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const NONE: [u8; 4] = [0; 4];
    /// Red and blue as a table of colors has them.
    const TABLE: [u8; 8] = [0, 0, 255, 0, 255, 0, 0, 0];

    /// A file of 2 by 2 pixels of `bits` with a table: red, blue above blue,
    /// red.
    fn indexed(bits: u16, height: i32) -> Vec<u8> {
        let rows: [[u8; 4]; 2] = match bits {
            1 => [[0x80, 0, 0, 0], [0x40, 0, 0, 0]],
            4 => [[0x10, 0, 0, 0], [0x01, 0, 0, 0]],
            _ => [[1, 0, 0, 0], [0, 1, 0, 0]],
        };
        let mut rest = [0; 0].to_vec();
        // Two colors are used.
        let mut dib = dib(40, (2, height), bits, 0, &rest);
        dib[32] = 2;
        rest.extend(TABLE);
        rest.extend(rows.concat());
        dib.extend(rest);
        file(&dib, 48)
    }

    #[test]
    fn colors_of_a_table_are_read_from_the_bottom_or_the_top() {
        for bits in [1, 4, 8] {
            assert_eq!(rgba(&indexed(bits, 2)), [RED, BLUE, BLUE, RED].concat(), "{bits}");
            assert_eq!(rgba(&indexed(bits, -2)), [BLUE, RED, RED, BLUE].concat(), "{bits}");
        }
        let header = probe(&indexed(8, 2)).unwrap();
        assert_eq!((header.format(), header.width(), header.height()), (Format::Bmp, 2, 2));
    }

    #[test]
    fn a_core_header_has_colors_of_three_bytes() {
        let mut dib = 12u32.to_le_bytes().to_vec();
        for number in [2u16, 1, 1, 8] {
            dib.extend(number.to_le_bytes());
        }
        let mut table = vec![0; 768];
        table[..6].copy_from_slice(&[0, 0, 255, 255, 0, 0]);
        dib.extend(table);
        dib.extend([1, 0, 0, 0]);
        assert_eq!(rgba(&file(&dib, 780)), [BLUE, RED].concat());
    }

    #[test]
    fn pixels_of_many_bits_are_read() {
        // 24 bits, the row padded to four bytes.
        let plain = dib(40, (1, 2), 24, 0, &[0, 0, 255, 0, 255, 0, 0, 0]);
        assert_eq!(rgba(&file(&plain, 40)), [BLUE, RED].concat());
        // 16 bits, 5 a color, and 5, 6 and 5 by bit fields.
        let five = dib(40, (2, 1), 16, 0, &[0, 0x7c, 0x1f, 0]);
        assert_eq!(rgba(&file(&five, 40)), [RED, BLUE].concat());
        let mut rest = [0xf800u32, 0x07e0, 0x001f].map(u32::to_le_bytes).concat();
        rest.extend([0, 0xf8, 0x1f, 0]);
        let six = dib(40, (2, 1), 16, 3, &rest);
        assert_eq!(rgba(&file(&six, 52)), [RED, BLUE].concat());
    }

    #[test]
    fn the_fourth_byte_is_alpha_only_where_one_is_not_zero() {
        let without = dib(40, (2, 1), 32, 0, &[0, 0, 255, 0, 255, 0, 0, 0]);
        assert_eq!(rgba(&file(&without, 40)), [RED, BLUE].concat());
        let with = dib(40, (2, 1), 32, 0, &[0, 0, 255, 128, 255, 0, 0, 0]);
        assert_eq!(rgba(&file(&with, 40)), [255, 0, 0, 128, 0, 0, 255, 0]);
        // A v4 header's masks: red in the low byte, alpha in the high one.
        let mut rest = [0xffu32, 0xff00, 0xff_0000, 0xff00_0000].map(u32::to_le_bytes).concat();
        rest.resize(68, 0);
        rest.extend([255, 0, 0, 7]);
        let fields = dib(108, (1, 1), 32, 3, &rest);
        assert_eq!(rgba(&file(&fields, 108)), [255, 0, 0, 7]);
    }

    #[test]
    fn a_v5_header_gives_its_profile() {
        let mut rest = vec![0; 84];
        rest[16..20].copy_from_slice(&super::PROFILE_EMBEDDED.to_le_bytes());
        rest[72..76].copy_from_slice(&128u32.to_le_bytes());
        rest[76..80].copy_from_slice(&3u32.to_le_bytes());
        rest.extend([1, 2, 3, 0]);
        rest.extend(b"icc");
        let image = Image::decode(&file(&dib(124, (1, 1), 32, 0, &rest), 124)).unwrap();
        assert_eq!(image.profile, Profile::Icc(b"icc"[..].into()));
    }

    #[test]
    fn what_runs_skip_is_transparent() {
        let mut rest = TABLE.to_vec();
        // One red; a move by one right and one up; two given one by one.
        rest.extend([1, 0, 0, 2, 1, 1, 0, 0, 0, 3, 1, 1, 1, 0, 0, 1]);
        let mut runs = dib(40, (5, 2), 8, 1, &rest);
        runs[32] = 2;
        let top = [NONE, NONE, NONE, NONE, NONE];
        let bottom = [RED, NONE, NONE, NONE, NONE];
        let pixels = rgba(&file(&runs, 48));
        assert_eq!(pixels[20..], bottom.concat());
        assert_eq!(pixels[..20], top.concat());

        let mut rest = TABLE.to_vec();
        // Three in turn, blue and red; then three given: red, blue, red.
        rest.extend([3, 0x10, 0, 3, 0x01, 0x00, 0, 1]);
        let mut runs = dib(40, (6, 1), 4, 2, &rest);
        runs[32] = 2;
        assert_eq!(rgba(&file(&runs, 48)), [BLUE, RED, BLUE, RED, BLUE, RED].concat());
    }

    #[test]
    fn what_is_no_bitmap_is_not_taken_for_one() {
        assert_eq!(probe(b"BMW is a car, not a picture at all"), Err(ImageError::Unknown));
        let odd = file(&dib(40, (1, 1), 7, 0, &[0; 4]), 40);
        assert_eq!(probe(&odd), Err(ImageError::Damaged));
        let vast = file(&dib(40, (60_000, 60_000), 24, 0, &[]), 40);
        assert_eq!(probe(&vast), Err(ImageError::TooLarge));
        let short = file(&dib(40, (4, 4), 24, 0, &[0; 12]), 40);
        assert_eq!(Image::decode(&short).unwrap_err(), ImageError::Damaged);
    }

    #[test]
    fn a_broken_file_never_panics() {
        for bits in [1, 4, 8] {
            broken::every_way(&indexed(bits, 2));
        }
        let mut rest = TABLE.to_vec();
        rest.extend([3, 0, 0, 2, 1, 1, 0, 3, 1, 0, 1, 0, 0, 1]);
        broken::every_way(&file(&dib(40, (5, 3), 8, 1, &rest), 48));
    }
}
