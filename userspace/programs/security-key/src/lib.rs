// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Security keys on USB: CTAP2 over HID, with PINs and the secrets a key
//! derives.

#![forbid(unsafe_code)]

pub mod cbor;
pub mod pin;

/// Fills `bytes` with random ones from the kernel.
fn random(bytes: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(bytes).map_err(|err| Error::Device(std::io::Error::other(err.to_string())))
}

/// Why a key did not do what was asked.
#[derive(Debug)]
pub enum Error {
    /// It could not be reached, or was unplugged.
    Device(std::io::Error),
    /// It answered what no key may.
    Answer,
    /// A PIN that no key takes: too short or too long.
    PinLength,
}
