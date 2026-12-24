// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows' icons and cursors (ICO and CUR): a directory of pictures of one
//! thing in several sizes, each a PNG file or a DIB with a mask (`bmp`).
//!
//! The size a picture is chosen by is the one its own header says, not the
//! directory's, which stops at 256. A picture whose header cannot be read
//! is passed over.

use std::cmp::Reverse;

use super::bmp::{self, u16_at, u32_at};
use super::decode::{self, Decoded};
use super::{ImageError, Limits};

/// The bytes before the directory's entries, and of one of them.
const HEADER: usize = 6;
const ENTRY: usize = 16;

/// The most pictures a file may name. Icons have a dozen.
const PICTURES_MAX: usize = 1024;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// One of the pictures.
struct Picture<'a> {
    bytes: &'a [u8],
    width: u16,
    height: u16,
    /// How many bits a pixel has.
    bits: u16,
}

/// Whether `bytes` begins as an ICO or CUR file does. The signature is two
/// zeros and a small number, which begins much else, so the first entry of
/// the directory must make sense too.
pub(super) fn is_one(bytes: &[u8]) -> bool {
    let count = u16_at(bytes, 4).map_or(0, usize::from);
    let at = u32_at(bytes, HEADER + 12).ok().and_then(|at| usize::try_from(at).ok());
    matches!(bytes.get(..4), Some([0, 0, 1 | 2, 0]))
        && (1..=PICTURES_MAX).contains(&count)
        && bytes.get(HEADER + 3) == Some(&0)
        && u32_at(bytes, HEADER + 8).is_ok_and(|length| length > 0)
        && at.is_some_and(|at| at >= HEADER + count * ENTRY)
}

/// What the header of the picture `bytes` says of it.
fn read(bytes: &[u8]) -> Result<Picture<'_>, ImageError> {
    let (width, height, bits) = if bytes.starts_with(PNG) {
        let side = |at: usize| {
            let four = bytes.get(at..at + 4).and_then(|four| four.try_into().ok());
            four.map(u32::from_be_bytes).ok_or(ImageError::Damaged)
        };
        let (width, height) = decode::checked(side(16)?, side(20)?, Limits::PIXELS)?;
        let &[depth, color] = bytes.get(24..26).ok_or(ImageError::Damaged)? else {
            return Err(ImageError::Damaged);
        };
        let channels = match color {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        };
        (width, height, u16::from(depth) * channels)
    } else {
        bmp::dib_size(bytes)?
    };
    Ok(Picture { bytes, width, height, bits })
}

/// The picture for the box `within`: the smallest that covers it, else the
/// largest; of two of one size the one with more bits.
fn best(file: &[u8], within: Option<(u16, u16)>) -> Result<Picture<'_>, ImageError> {
    let count = usize::from(u16_at(file, 4)?).min(PICTURES_MAX);
    let mut why = ImageError::Damaged;
    let mut pictures = Vec::new();
    for entry in 0..count {
        let at = HEADER + entry * ENTRY;
        let (Ok(length), Ok(start)) = (u32_at(file, at + 8), u32_at(file, at + 12)) else { break };
        let (Ok(length), Ok(start)) = (usize::try_from(length), usize::try_from(start)) else {
            continue;
        };
        let Some(bytes) = file.get(start..start.saturating_add(length)) else { continue };
        match read(bytes) {
            Ok(picture) => pictures.push(picture),
            Err(ImageError::TooLarge) => why = ImageError::TooLarge,
            Err(_) => {}
        }
    }
    let area = |picture: &Picture| u64::from(picture.width) * u64::from(picture.height);
    let covers = |picture: &Picture| {
        within.is_some_and(|(width, height)| picture.width >= width || picture.height >= height)
    };
    let smallest = pictures.iter().filter(|picture| covers(picture));
    let smallest = smallest.min_by_key(|picture| (area(picture), Reverse(picture.bits)));
    let chosen =
        smallest.or_else(|| pictures.iter().max_by_key(|picture| (area(picture), picture.bits)));
    let chosen = chosen.ok_or(why)?;
    Ok(Picture { ..*chosen })
}

/// The size of the largest picture of the ICO file `bytes`.
pub(super) fn size(bytes: &[u8]) -> Result<(u16, u16), ImageError> {
    let picture = best(bytes, None)?;
    Ok((picture.width, picture.height))
}

/// The picture of the ICO file `bytes` for the box `within`.
pub(super) fn decode(bytes: &[u8], within: Option<(u16, u16)>) -> Result<Decoded, ImageError> {
    let picture = best(bytes, within)?;
    if picture.bytes.starts_with(PNG) {
        decode::decode_png(picture.bytes)
    } else {
        bmp::decode_dib(picture.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::super::bmp::tests::dib;
    use super::super::{Format, Image, ImageError, ImageKind, PixelFormat, Profile, broken, probe};

    /// The ICO file of `pictures`.
    fn file(pictures: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0, 0, 1, 0];
        out.extend(u16::try_from(pictures.len()).unwrap().to_le_bytes());
        let mut at = 6 + 16 * pictures.len();
        for picture in pictures {
            out.extend([0; 8]);
            out.extend(u32::try_from(picture.len()).unwrap().to_le_bytes());
            out.extend(u32::try_from(at).unwrap().to_le_bytes());
            at += picture.len();
        }
        out.extend(pictures.concat());
        out
    }

    /// A DIB of `side` pixels of 24 bits, all of `blue`, whose mask hides
    /// the first of the bottom row.
    fn masked(side: u8, blue: u8) -> Vec<u8> {
        let stride = (usize::from(side) * 3).next_multiple_of(4);
        let mut rows = Vec::new();
        for _ in 0..side {
            let mut row = [blue, 0, 0].repeat(side.into());
            row.resize(stride, 0);
            rows.extend(row);
        }
        let mut mask = vec![0; usize::from(side).div_ceil(32) * 4 * usize::from(side)];
        mask[0] = 0x80;
        rows.extend(mask);
        dib(40, (side.into(), i32::from(side) * 2), 24, 0, &rows)
    }

    fn png(side: u16) -> Vec<u8> {
        let pixels = vec![7; usize::from(side) * usize::from(side) * 3];
        let image = Image::from_pixels(side, side, PixelFormat::Rgb8, Profile::Srgb, pixels);
        image.unwrap().encode(ImageKind::Png).unwrap()
    }

    #[test]
    fn a_mask_makes_pixels_transparent() {
        let image = Image::decode(&file(&[masked(2, 9)])).unwrap();
        let blue = [0, 0, 9, 255];
        assert_eq!(*image.pixels, [blue, blue, [0; 4], blue].concat());
    }

    #[test]
    fn the_smallest_picture_that_covers_the_box_is_taken() {
        let icons = file(&[masked(16, 1), masked(32, 2), png(64)]);
        let header = probe(&icons).unwrap();
        assert_eq!((header.format(), header.width(), header.height()), (Format::Ico, 64, 64));
        let at = |side| {
            let image = Image::decode_within(&icons, side, side).unwrap();
            (image.width(), image.pixels[2])
        };
        assert_eq!(at(16), (16, 1));
        assert_eq!(at(20), (20, 2));
        assert_eq!(at(33), (33, 7));
        assert_eq!(at(200), (64, 7));
    }

    #[test]
    fn a_broken_picture_is_passed_over() {
        let icons = file(&[b"nothing".to_vec(), masked(2, 9)]);
        assert_eq!(Image::decode(&icons).unwrap().width(), 2);
        assert_eq!(probe(&file(&[b"nothing".to_vec()])), Err(ImageError::Damaged));
        assert_eq!(probe(&file(&[])), Err(ImageError::Unknown));
        assert_eq!(probe(&[0, 0, 1, 0, 9, 9, 9, 9]), Err(ImageError::Unknown));
    }

    #[test]
    fn a_broken_file_never_panics() {
        broken::every_way(&file(&[masked(3, 9), png(2)]));
    }
}
