// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The TPM's event log as `tpm` and the stub read it. The firmware writes it,
//! and anyone who can change the startup files or the disk decides part of
//! what is in it. The target asks that no input panics: reading the log,
//! replaying every register it names, and measuring an entry whose end is not
//! known, as one of the firmware's final events table is.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use measured::log::{Algorithm, Log, Sizes};

fuzz_target!(|data: &[u8]| {
    if let Ok(log) = Log::parse(data) {
        for event in log.events() {
            let _ = log.replay(event.pcr, Algorithm::Sha256, &|_| None);
        }
    }
    if let Ok((sizes, header)) = Sizes::of(data) {
        let rest = &data[header..];
        let _ = sizes.event_len(|n| &rest[..n.min(rest.len())]);
    }
});
