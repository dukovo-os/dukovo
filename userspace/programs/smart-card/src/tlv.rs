// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! BER-TLV with definite lengths, as a card's objects (ISO 7816-4) and a
//! certificate's DER are written.

/// One object.
#[derive(Clone, Copy)]
pub(crate) struct Tlv<'a> {
    /// The tag's bytes as one number.
    pub tag: u32,
    /// What it holds.
    pub value: &'a [u8],
    /// The object whole, tag and length included.
    pub whole: &'a [u8],
}

/// Reads the object at the start of `input` and gives what follows it; `None`
/// for bytes that hold no whole object.
pub(crate) fn next(input: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let (&first, mut rest) = input.split_first()?;
    let mut tag = u32::from(first);
    if first & 0x1f == 0x1f {
        // No tag a card or certificate uses is longer than three bytes.
        for at in 0.. {
            let (&byte, after) = rest.split_first()?;
            rest = after;
            tag = tag << 8 | u32::from(byte);
            if byte & 0x80 == 0 {
                break;
            }
            if at == 1 {
                return None;
            }
        }
    }
    let (&first, mut rest) = rest.split_first()?;
    let mut length = usize::from(first);
    if first & 0x80 != 0 {
        let count = usize::from(first & 0x7f);
        if !(1..=3).contains(&count) {
            return None;
        }
        let (bytes, after) = rest.split_at_checked(count)?;
        length = bytes.iter().fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        rest = after;
    }
    let (value, after) = rest.split_at_checked(length)?;
    let whole = &input[..input.len() - after.len()];
    Some((Tlv { tag, value, whole }, after))
}

/// The value of the first object with `tag` among those that `input` is made
/// of.
pub(crate) fn find(mut input: &[u8], tag: u32) -> Option<&[u8]> {
    while let Some((object, rest)) = next(input) {
        if object.tag == tag {
            return Some(object.value);
        }
        input = rest;
    }
    None
}

/// The object with `tag` that holds `parts`, one after another, of at most
/// 65535 bytes together.
pub(crate) fn object(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut object = Vec::with_capacity(length + 4);
    object.push(tag);
    let [.., high, low] = length.to_be_bytes();
    match length {
        0..=0x7f => object.push(low),
        0x80..=0xff => object.extend_from_slice(&[0x81, low]),
        _ => object.extend_from_slice(&[0x82, high, low]),
    }
    for part in parts {
        object.extend_from_slice(part);
    }
    object
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_are_read_as_they_are_written() {
        for length in [0, 127, 128, 255, 256, 5000] {
            let value = vec![7; length];
            let written = object(0x53, &[&value]);
            assert_eq!(find(&written, 0x53), Some(&value[..]), "{length}");
        }
        assert_eq!(find(&[0x5f, 0x2f, 2, 0x40, 0, 0x4f, 0], 0x5f2f), Some(&[0x40, 0][..]));
    }

    #[test]
    fn a_length_past_the_end_holds_nothing() {
        for bytes in
            [&[0x30, 5, 1][..], &[0x30, 0x80], &[0x30, 0x84, 1, 0, 0, 0], &[0x30, 0x83, 0xff]]
        {
            assert!(next(bytes).is_none(), "{bytes:02x?}");
        }
        assert!(next(&[0x5f, 0x81, 0x81, 0x01, 0]).is_none());
    }
}
