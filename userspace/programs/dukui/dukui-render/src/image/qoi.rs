// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The "Quite OK Image" format, as its specification (qoiformat.org,
//! version 1.0) has it: a header of 14 bytes, then chunks that each give
//! one pixel or a run of the one before.

use super::decode::{self, Decoded};
use super::scale::{Orientation, Pixels};
use super::{Alpha, ImageError, Limits, Profile};

/// The bytes of the header: the signature, the size, the channels and the
/// color space.
const HEADER: usize = 14;

/// The size of the picture of the QOI file `bytes`.
pub(super) fn size(bytes: &[u8]) -> Result<(u16, u16), ImageError> {
    let side = |at: usize| {
        let four = bytes.get(at..at + 4).and_then(|four| four.try_into().ok());
        four.map(u32::from_be_bytes).ok_or(ImageError::Damaged)
    };
    decode::checked(side(4)?, side(8)?, Limits::PIXELS)
}

/// The picture of the QOI file `bytes`. The marker at its end is not asked
/// for: a file that gives every pixel is whole enough.
pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let (width, height) = size(bytes)?;
    let Some(&[channels @ (3 | 4), space @ (0 | 1)]) = bytes.get(12..HEADER) else {
        return Err(ImageError::Damaged);
    };
    let (width, height) = (usize::from(width), usize::from(height));
    let count = width * height;
    let mut out = Vec::with_capacity(count * 4);
    let mut seen = [[0u8; 4]; 64];
    let mut pixel = [0, 0, 0, 255];
    let mut chunks = bytes[HEADER..].iter().copied();
    let mut next = || chunks.next().ok_or(ImageError::Damaged);
    while out.len() < count * 4 {
        let tag = next()?;
        let mut run = 1;
        match tag {
            0xfe => pixel = [next()?, next()?, next()?, pixel[3]],
            0xff => pixel = [next()?, next()?, next()?, next()?],
            0x00..=0x3f => pixel = seen[usize::from(tag)],
            // Each channel differs from the last by -2 to 1.
            0x40..=0x7f => {
                for (channel, shift) in pixel.iter_mut().zip([4, 2, 0]) {
                    *channel = channel.wrapping_add((tag >> shift) & 3).wrapping_sub(2);
                }
            }
            // Green by -32 to 31, red and blue by as much and -8 to 7.
            0x80..=0xbf => {
                let others = next()?;
                let green = (tag & 0x3f).wrapping_sub(32);
                let beside = green.wrapping_sub(8);
                pixel[0] = pixel[0].wrapping_add(beside).wrapping_add(others >> 4);
                pixel[1] = pixel[1].wrapping_add(green);
                pixel[2] = pixel[2].wrapping_add(beside).wrapping_add(others & 0x0f);
            }
            0xc0.. => run = usize::from(tag & 0x3f) + 1,
        }
        let [red, green, blue, alpha] = pixel.map(usize::from);
        seen[(red * 3 + green * 5 + blue * 7 + alpha * 11) % 64] = pixel;
        let shown = if channels == 3 { [pixel[0], pixel[1], pixel[2], 255] } else { pixel };
        for _ in 0..run.min(count - out.len() / 4) {
            out.extend_from_slice(&shown);
        }
    }
    // The other color space is linear light with sRGB's primaries (CICP
    // transfer 8).
    let profile = match space {
        0 => Profile::Srgb,
        _ => Profile::Cicp { primaries: 1, transfer: 8, matrix: 0, full_range: true },
    };
    let pixels = Pixels { width, height, bytes: out };
    Ok(Decoded { pixels, alpha: Alpha::Straight, orientation: Orientation::Upright, profile })
}

#[cfg(test)]
mod tests {
    use super::super::{Format, Image, ImageError, Profile, broken, probe};

    /// The QOI file of `chunks`.
    fn file(width: u32, height: u32, channels: u8, space: u8, chunks: &[u8]) -> Vec<u8> {
        let mut out = b"qoif".to_vec();
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([channels, space]);
        out.extend(chunks);
        out.extend([0, 0, 0, 0, 0, 0, 0, 1]);
        out
    }

    /// A color, the same again twice, one by small differences, one by
    /// green's, the first from its place 9 in the index, and one with alpha.
    const CHUNKS: &[u8] = &[0xfe, 10, 20, 30, 0xc1, 0x7f, 0xa0 | 2, 0x88, 9, 0xff, 1, 2, 3, 4];

    #[test]
    fn every_kind_of_chunk_is_read() {
        let first = [10, 20, 30, 255];
        let header = probe(&file(7, 1, 4, 0, CHUNKS)).unwrap();
        assert_eq!((header.format(), header.width(), header.height()), (Format::Qoi, 7, 1));
        let image = Image::decode(&file(7, 1, 4, 0, CHUNKS)).unwrap();
        let expected =
            [first, first, first, [11, 21, 31, 255], [13, 23, 33, 255], first, [1, 2, 3, 4]];
        assert_eq!(*image.pixels, expected.concat());
        let opaque = Image::decode(&file(7, 1, 3, 1, CHUNKS)).unwrap();
        assert_eq!(opaque.pixels[24..], [1, 2, 3, 255]);
        assert!(matches!(opaque.profile, Profile::Cicp { transfer: 8, .. }));
    }

    #[test]
    fn a_run_ends_with_the_picture() {
        let image = Image::decode(&file(2, 1, 4, 0, &[0xfd])).unwrap();
        assert_eq!(*image.pixels, [0, 0, 0, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn a_broken_or_vast_file_is_refused_and_never_panics() {
        assert_eq!(probe(&file(0, 1, 4, 0, &[])), Err(ImageError::Damaged));
        assert_eq!(probe(&file(65_535, 65_535, 4, 0, &[])), Err(ImageError::TooLarge));
        assert_eq!(Image::decode(&file(1, 1, 5, 0, &[0xc0])).unwrap_err(), ImageError::Damaged);
        assert_eq!(Image::decode(&file(100, 1, 4, 0, &[])).unwrap_err(), ImageError::Damaged);
        broken::every_way(&file(7, 1, 4, 0, CHUNKS));
    }
}
