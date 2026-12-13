// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules an account's picture keeps (ADR 1127): how long it is, what
//! it starts as and how large it says it is, read from its first bytes
//! and never by decoding it. authd(8) checks them as it takes a picture,
//! and sessiond(8)'s decoder again before it decodes one.

/// The most bytes a picture has.
pub const MAX_BYTES: usize = 512 * 1024;

/// The most pixels a picture's width or height is.
pub const MAX_SIDE: u32 = 4096;

/// Why a picture is refused when it is too long.
pub const TOO_LONG: &str = "a picture is at most 512 KiB";
/// Why a picture is refused when it starts as neither a PNG nor a JPEG,
/// or its header is cut short before it gives a size.
pub const WRONG_KIND: &str = "a picture is a PNG or a JPEG";
/// Why a picture is refused when a side is zero or too long.
pub const TOO_LARGE: &str = "a picture is at most 4096 by 4096 pixels";

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// The width and height `bytes`, a whole picture or its first part, says
/// it has.
///
/// # Errors
///
/// The words to refuse it with: it is longer than [`MAX_BYTES`], it is no
/// PNG or JPEG or gives no size, or a side is zero or above [`MAX_SIDE`].
pub fn size_of(bytes: &[u8]) -> Result<(u32, u32), &'static str> {
    if bytes.len() > MAX_BYTES {
        return Err(TOO_LONG);
    }
    let (width, height) = if bytes.starts_with(&PNG) {
        png_size(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        jpeg_size(bytes)
    } else {
        None
    }
    .ok_or(WRONG_KIND)?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(TOO_LARGE);
    }
    Ok((width, height))
}

fn be32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

/// A PNG's IHDR chunk comes first: its length, its name, then the width
/// and the height.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    Some((be32(bytes.get(16..)?)?, be32(bytes.get(20..)?)?))
}

/// Walks a JPEG's markers to its first baseline or extended or
/// progressive frame header (SOF0, SOF1, SOF2), whose precision byte is
/// followed by the height and the width.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // Fill bytes may come before a marker.
        while *bytes.get(at)? == 0xff && *bytes.get(at + 1)? == 0xff {
            at += 1;
        }
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        at += 2;
        match marker {
            // No length follows: stuffing, TEM, the restarts.
            0x00 | 0x01 | 0xd0..=0xd7 => continue,
            // The image's data starts, or it ends, with no frame header.
            0xd8..=0xda => return None,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        if (0xc0..=0xc2).contains(&marker) {
            let height = u32::from(u16::from_be_bytes([*bytes.get(at + 3)?, *bytes.get(at + 4)?]));
            let width = u32::from(u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]));
            return Some((width, height));
        }
        if length < 2 {
            return None;
        }
        at += length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = PNG.to_vec();
        bytes.extend([0, 0, 0, 13]);
        bytes.extend(b"IHDR");
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 2, 0, 0, 0]);
        bytes
    }

    fn jpeg(marker: u8, width: u16, height: u16) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8];
        // An APP0 segment before the frame header.
        bytes.extend([0xff, 0xe0, 0, 6, b'J', b'F', b'I', b'F']);
        bytes.extend([0xff, marker, 0, 11, 8]);
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([1, 1, 0x11, 0]);
        bytes
    }

    #[test]
    fn a_png_gives_its_size() {
        assert_eq!(size_of(&png(640, 480)), Ok((640, 480)));
    }

    #[test]
    fn a_jpeg_gives_its_size_after_an_app_segment() {
        assert_eq!(size_of(&jpeg(0xc0, 300, 200)), Ok((300, 200)));
        assert_eq!(size_of(&jpeg(0xc1, 300, 200)), Ok((300, 200)));
    }

    #[test]
    fn a_progressive_jpeg_gives_its_size() {
        assert_eq!(size_of(&jpeg(0xc2, 1024, 768)), Ok((1024, 768)));
    }

    #[test]
    fn a_cut_short_header_gives_no_size() {
        assert_eq!(size_of(&png(8, 8)[..20]), Err(WRONG_KIND));
        assert_eq!(size_of(&jpeg(0xc0, 8, 8)[..14]), Err(WRONG_KIND));
        assert_eq!(size_of(&PNG), Err(WRONG_KIND));
    }

    #[test]
    fn a_jpeg_with_no_frame_header_gives_no_size() {
        let bytes = [0xff, 0xd8, 0xff, 0xda, 0, 2, 0, 0];
        assert_eq!(size_of(&bytes), Err(WRONG_KIND));
    }

    #[test]
    fn a_side_of_zero_or_above_the_most_is_refused() {
        assert_eq!(size_of(&png(0, 10)), Err(TOO_LARGE));
        assert_eq!(size_of(&png(10, 4097)), Err(TOO_LARGE));
        assert_eq!(size_of(&png(4096, 4096)), Ok((4096, 4096)));
        assert_eq!(size_of(&jpeg(0xc0, 5000, 10)), Err(TOO_LARGE));
        assert_eq!(size_of(&jpeg(0xc0, 10, 0)), Err(TOO_LARGE));
    }

    #[test]
    fn another_kind_is_refused() {
        assert_eq!(size_of(b"GIF89a............................"), Err(WRONG_KIND));
        assert_eq!(size_of(&[]), Err(WRONG_KIND));
    }

    #[test]
    fn more_than_the_most_bytes_is_refused() {
        let mut bytes = png(8, 8);
        bytes.resize(MAX_BYTES + 1, 0);
        assert_eq!(size_of(&bytes), Err(TOO_LONG));
        bytes.truncate(MAX_BYTES);
        assert_eq!(size_of(&bytes), Ok((8, 8)));
    }
}
