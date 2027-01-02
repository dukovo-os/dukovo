// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The TPM 2.0, as Dukovo uses it: to read its registers (PCRs), and to
//! seal secrets, such as the key of an encrypted disk, that it gives back
//! only while its registers say that the same system started. Written from
//! the TCG's TPM 2.0 Library specification, parts 1 to 3.
//!
//! - [`Tpm::open`] takes the chip (`/devices/tpm0`, which one program holds
//!   at a time, ADR 0972), and empties it of what the last program left.
//! - [`seal`] makes and opens sealed secrets: [`seal::seal`] and
//!   [`seal::unseal`], to a [`policy::Policy`] of registers and, if its
//!   owner likes, a PIN.
//! - [`session`] is how the secrets travel: encrypted between this program
//!   and the chip, with a key only the chip's storage key can work out, so
//!   that a probe on the bus between the two, which on many boards is easy
//!   to reach, reads nothing. It is no defense against a device on the bus
//!   that sends the chip commands of its own, which only a PIN is.
//!
//! The chip is not trusted more than it has to be: every length in an
//! answer is checked, and an answer of a session counts only with its
//! proof.

#![forbid(unsafe_code)]

mod error;
pub mod policy;
pub mod seal;
pub mod session;
#[cfg(any(test, feature = "swtpm"))]
pub mod swtpm;
mod tpm;
mod wire;

pub use error::Error;
pub use tpm::{DEVICE, Tpm, Transport};

#[cfg(test)]
mod tests;

/// A digest of SHA-256, the one hash Dukovo uses the TPM with.
pub type Digest = [u8; 32];
