// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one Exif tag a picture is drawn by: its orientation.
//!
//! Cameras store a photo as the sensor read it and say in IFD0's tag 274
//! how to turn it upright. This reader follows the TIFF header to IFD0 and
//! reads that tag alone, so the rest of a file's metadata, and every
//! offset it holds, is never followed.

use super::scale::Orientation;

/// The orientation tag of the first IFD.
const ORIENTATION: u16 = 0x0112;
/// TIFF's type for an unsigned 16-bit value.
const SHORT: u16 = 3;
/// The bytes of one IFD entry: tag, type, count and value.
const ENTRY: usize = 12;

/// The orientation that the Exif block `bytes` gives, or upright where the
/// block has none or cannot be read.
///
/// `bytes` starts at the TIFF header, or at the `Exif\0\0` that JPEG's APP1
/// segment and some PNG and WebP writers put before it.
pub(super) fn orientation(bytes: &[u8]) -> Orientation {
    read(bytes.strip_prefix(b"Exif\0\0").unwrap_or(bytes)).unwrap_or(Orientation::Upright)
}

fn read(tiff: &[u8]) -> Option<Orientation> {
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let pair: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let quad: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(quad) } else { u32::from_be_bytes(quad) })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    let entries = usize::from(u16_at(ifd)?);
    // A count past the block's end reads nothing further than the block.
    (0..entries).find_map(|index| {
        let entry = ifd.checked_add(2)?.checked_add(index.checked_mul(ENTRY)?)?;
        if u16_at(entry)? != ORIENTATION || u16_at(entry + 2)? != SHORT {
            return None;
        }
        Orientation::from_exif(u16_at(entry + 8)?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TIFF block whose IFD0 holds `entries`, each a tag, a type and a
    /// short value.
    fn tiff(little: bool, entries: &[(u16, u16, u16)]) -> Vec<u8> {
        let u16_bytes = |value: u16| if little { value.to_le_bytes() } else { value.to_be_bytes() };
        let u32_bytes = |value: u32| if little { value.to_le_bytes() } else { value.to_be_bytes() };
        let mut out = Vec::new();
        out.extend_from_slice(if little { b"II" } else { b"MM" });
        out.extend_from_slice(&u16_bytes(42));
        out.extend_from_slice(&u32_bytes(8));
        out.extend_from_slice(&u16_bytes(u16::try_from(entries.len()).unwrap()));
        for &(tag, kind, value) in entries {
            out.extend_from_slice(&u16_bytes(tag));
            out.extend_from_slice(&u16_bytes(kind));
            out.extend_from_slice(&u32_bytes(1));
            out.extend_from_slice(&u16_bytes(value));
            out.extend_from_slice(&[0, 0]);
        }
        out
    }

    #[test]
    fn the_tag_is_read_in_either_byte_order() {
        let block = tiff(true, &[(0x010f, 2, 0), (ORIENTATION, SHORT, 6)]);
        assert_eq!(orientation(&block), Orientation::Rotate90);
        let block = tiff(false, &[(ORIENTATION, SHORT, 3)]);
        assert_eq!(orientation(&block), Orientation::Rotate180);
    }

    #[test]
    fn the_app1_prefix_is_skipped() {
        let mut block = b"Exif\0\0".to_vec();
        block.extend(tiff(false, &[(ORIENTATION, SHORT, 8)]));
        assert_eq!(orientation(&block), Orientation::Rotate270);
    }

    #[test]
    fn an_unreadable_block_is_upright() {
        assert_eq!(orientation(b""), Orientation::Upright);
        assert_eq!(orientation(b"II*\0"), Orientation::Upright);
        assert_eq!(orientation(&tiff(true, &[(ORIENTATION, SHORT, 9)])), Orientation::Upright);
        assert_eq!(orientation(&tiff(true, &[(ORIENTATION, 4, 6)])), Orientation::Upright);
        let mut cut = tiff(true, &[(ORIENTATION, SHORT, 6)]);
        cut.truncate(16);
        assert_eq!(orientation(&cut), Orientation::Upright);
        let mut far = tiff(true, &[]);
        far[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(orientation(&far), Orientation::Upright);
    }
}
