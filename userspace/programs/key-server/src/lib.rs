// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Disks that open by themselves while a key server on their own network
//! answers (ADRs 0983 and 0984), so that a disk or a computer that was
//! carried away stays locked.
//!
//! The protocol is Tang's, as its README publishes it: a client makes a key
//! together with one of the server's ([`exchange`]), encrypts a secret with
//! it, and forgets the half it would need to make the key again, which only
//! the server can then help with. What it asks the server is blinded, so
//! that neither the server nor anyone on the wire learns the key, or even
//! which client asked; HTTP without TLS is enough. The client's [`Binding`]
//! is the token that Clevis keeps in a LUKS2 header, so that a disk bound
//! here opens on Linux and one bound there opens here.
//!
//! key-server(8) is the server, around [`Keys`] and [`answer`]; encrypt(8)
//! binds, and unlock-root(8) and unlock(8) recover. Each [`Error`] says what
//! was wrong with what the other side sent. `tests/peers.rs` runs both
//! halves against Tang and Clevis themselves, where they are installed.
//!
//! Whatever comes from the network or from a disk's header may have been
//! written by anybody: sizes are bounded, and points are checked to be on
//! the curve, before anything is computed with them.

#![forbid(unsafe_code)]

mod client;
pub mod exchange;
pub mod http;
mod jose;
mod keys;
mod serve;

use std::fmt;

pub use client::{Advertisement, Binding};
pub use http::Place;
pub use jose::{Jwk, Use};
pub use keys::{Held, Keys};
pub use serve::{Reply, Request, answer};

/// The most bytes of a message that are read: an advertisement of a
/// hundred keys takes less.
pub const MESSAGE_MAX: usize = 64 * 1024;

/// What was wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// What the other side, or a header, holds is not as the protocol has
    /// it.
    Malformed(&'static str),
    /// A signature is missing or wrong: the keys are not the server's own.
    Unsigned,
    /// The secret does not decrypt: the server does not hold the key any
    /// more, or the binding is damaged.
    Locked,
    /// The server answered with this HTTP status.
    Status(u16),
    /// The server could not be asked.
    Unreached(String),
    /// The kernel gave no random bytes.
    NoRandom,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Malformed(what) => write!(f, "not as a key server writes it: {what}"),
            Error::Unsigned => f.write_str("its keys are not signed with a key that is trusted"),
            Error::Locked => f.write_str("what it answered does not open the secret"),
            Error::Status(404) => f.write_str("it does not hold the key any more"),
            Error::Status(status) => write!(f, "it answered with the HTTP status {status}"),
            Error::Unreached(why) => f.write_str(why),
            Error::NoRandom => f.write_str("the kernel gave no random bytes"),
        }
    }
}

impl std::error::Error for Error {}
