// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of the readers do to a whole file to see that a broken
//! one ends nothing.

use super::{Image, probe};

/// Reads `file` cut at each length, and with each byte changed.
pub(super) fn every_way(file: &[u8]) {
    let read = |bytes: &[u8]| {
        let _ = probe(bytes);
        let _ = Image::decode_within(bytes, 16, 16);
    };
    for cut in 0..file.len() {
        read(&file[..cut]);
    }
    let mut broken = file.to_vec();
    for at in 0..file.len() {
        for byte in [0, 1, 3, 0x7f, 0x80, 0xff] {
            broken[at] = byte;
            read(&broken);
        }
        broken[at] = file[at];
    }
}
