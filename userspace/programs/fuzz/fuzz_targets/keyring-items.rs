// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said of a keyring's entry (ADR 0986), which is read from the
//! keyring's file and from authd's answers: what reads, reads back the
//! same once written.

#![forbid(unsafe_code)]
#![no_main]

use accounts::item::About;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    let Ok(text) = std::str::from_utf8(input) else { return };
    if let Some(about) = About::parse(text) {
        assert!(About::parse(&about.whole_text()) == Some(about));
    }
});
