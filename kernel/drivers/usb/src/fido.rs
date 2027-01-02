// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Security keys (ADR 0988): HID interfaces that carry FIDO's messages in
//! reports of 64 bytes, each way on an interrupt endpoint (CTAP 2.1, 11.2).
//!
//! Only the report descriptor tells one from a keyboard: its collection is
//! of FIDO's usage page. Nothing in the reports is input.

/// FIDO's usage page, and its one usage: an authenticator.
const PAGE: u16 = 0xf1d0;
const AUTHENTICATOR: u16 = 0x01;

/// The kinds of items (HID 1.11, 6.2.2) that say what a collection is, each
/// by its prefix without the size of its data.
mod item {
    pub const USAGE_PAGE: u8 = 0x04;
    pub const USAGE: u8 = 0x08;
    pub const COLLECTION: u8 = 0xa0;
    /// What a long item starts with, whole.
    pub const LONG: u8 = 0xfe;
}
/// A collection's data: what an application reads as a whole.
const APPLICATION: u32 = 0x01;
/// A prefix's bits that say the item is a main one, when they are 0.
const TYPE: u8 = 0x0c;

/// Whether the HID interface with the report descriptor `descriptor` is a
/// security key's: its first collection is an authenticator.
pub fn is_one(descriptor: &[u8]) -> bool {
    let mut rest = descriptor;
    // The usage page that holds, and the last usage since the last main
    // item, with its page if it came with one.
    let mut page = 0;
    let mut usage = None;
    while let Some((&prefix, after)) = rest.split_first() {
        if prefix == item::LONG {
            // Its data's size, a tag, and the data.
            let size = after.first().map_or(0, |&size| usize::from(size));
            let Some(next) = after.get(2 + size..) else { return false };
            rest = next;
            continue;
        }
        let size = [0, 1, 2, 4][usize::from(prefix & 3)];
        let Some((data, next)) = after.split_at_checked(size) else { return false };
        rest = next;
        let value = data.iter().rev().fold(0, |value, &byte| value << 8 | u32::from(byte));
        match prefix & !3 {
            item::USAGE_PAGE => page = value as u16,
            item::USAGE if size == 4 => usage = Some(((value >> 16) as u16, value as u16)),
            item::USAGE => usage = Some((page, value as u16)),
            item::COLLECTION => {
                return value == APPLICATION && usage == Some((PAGE, AUTHENTICATOR));
            }
            kind if kind & TYPE == 0 => usage = None,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::is_one;

    /// The report descriptor of CTAP 2.1, 11.2.8.2, as most keys have it.
    const KEY: [u8; 34] = [
        0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x20, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75,
        0x08, 0x95, 0x40, 0x81, 0x02, 0x09, 0x21, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x95,
        0x40, 0x91, 0x02, 0xc0,
    ];

    #[test]
    fn an_authenticator_is_one_however_its_usage_is_written() {
        assert!(is_one(&KEY));
        // The page within the usage, after another page, a long item and
        // the limits of the values.
        let long = [
            0x05, 0x01, 0xfe, 0x02, 0x10, 0xa1, 0x01, 0x15, 0x00, 0x0b, 0x01, 0x00, 0xd0, 0xf1,
            0xa1, 0x01, 0xc0,
        ];
        assert!(is_one(&long));
    }

    #[test]
    fn a_keyboard_another_usage_and_a_cut_descriptor_are_none() {
        assert!(!is_one(&[0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0xc0]));
        // Of FIDO's page, but no authenticator; and no application.
        assert!(!is_one(&[0x06, 0xd0, 0xf1, 0x09, 0x02, 0xa1, 0x01, 0xc0]));
        assert!(!is_one(&[0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x02, 0xc0]));
        // A usage goes with the main item after it.
        let spent = [0x06, 0xd0, 0xf1, 0x09, 0x01, 0x81, 0x02, 0xa1, 0x01, 0xc0];
        assert!(!is_one(&spent));
        for length in 0..7 {
            assert!(!is_one(&KEY[..length]), "{length}");
        }
        assert!(!is_one(&[0xfe]));
        assert!(!is_one(&[0xfe, 0xff, 0x10, 0x00]));
    }
}
