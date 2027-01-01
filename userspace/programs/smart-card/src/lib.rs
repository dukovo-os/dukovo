// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Smart cards on USB: CCID, the cards' transmission protocols, and PIV.
//!
//! [`device`] opens a reader's file, `/devices/keys/cardN`. [`ccid`] talks to
//! the reader, which may take whole APDUs or only the blocks of a card's
//! protocol ([`t0`], [`t1`]); [`atr`] is what the card says of itself when it
//! is powered. [`apdu`] is the commands, and [`piv`] the application on them
//! that holds keys (NIST SP 800-73-4).
//!
//! A card and a reader are strangers: every length they send is checked
//! before it is used and every loop over their answers ends. keysd is the one
//! user of this crate; when a card misbehaves, its log carries the words of
//! [`Error`]. The tests next to each module script a reader or a card, and
//! the fuzz target `smart-card` runs the whole crate against arbitrary
//! answers.

#![forbid(unsafe_code)]

pub mod apdu;
pub mod atr;
pub mod ccid;
pub mod device;
mod error;
pub mod piv;
pub mod spki;
pub mod t0;
pub mod t1;
mod tlv;

pub use apdu::{Apdu, Card, Response};
pub use error::Error;
