// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The line breaks of a document, in the bytes of its text: a line feed, a
//! carriage return, the two together, and Unicode's other mandatory breaks.
//! Read as bytes, so that a line's end is found without making letters of
//! what is before it.

/// The bytes of the line break `bytes` starts with, 0 without one.
pub(super) fn starting(bytes: &[u8]) -> usize {
    match bytes {
        [b'\r', b'\n', ..] | [0xC2, 0x85, ..] => 2,
        [b'\n' | 0x0B | 0x0C | b'\r', ..] => 1,
        // The separators of lines and of paragraphs.
        [0xE2, 0x80, 0xA8 | 0xA9, ..] => 3,
        _ => 0,
    }
}

/// Where the lines of `text` after its first one begin.
pub(crate) fn starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut starts = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let long = starting(&bytes[at..]);
        at += long.max(1);
        if long > 0 {
            starts.push(at);
        }
    }
    starts
}

/// The bytes of the line break `bytes` ends with, 0 without one.
pub(super) fn ending(bytes: &[u8]) -> usize {
    match bytes {
        [.., b'\r', b'\n'] | [.., 0xC2, 0x85] => 2,
        [.., b'\n' | 0x0B | 0x0C | b'\r'] => 1,
        [.., 0xE2, 0x80, 0xA8 | 0xA9] => 3,
        _ => 0,
    }
}
