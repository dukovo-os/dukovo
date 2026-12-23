// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server's reading of a card's file (the `consent` crate,
//! ADR 1048): any bytes are refused or read, nothing panics, and a card that
//! was read is written and reads as the same.

#![forbid(unsafe_code)]
#![no_main]

use consent::{CARD_MOST, Card, Fault};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(card) = Card::read(data) else { return };
    match card.write() {
        Ok(file) => {
            let again = Card::read(&file).expect("a card that was written reads");
            assert_eq!(again, card);
            assert_eq!(again.write(), Ok(file));
        }
        // The file may leave out what has a default, and writing puts it
        // in, so a card near the limit can grow past it.
        Err(fault) => {
            assert!(data.len() > CARD_MOST / 2, "{fault}");
            assert_eq!(fault, Fault::Long("the card"));
        }
    }
});
