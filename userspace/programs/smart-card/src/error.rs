// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why something a card was asked failed, in words for the person whose card
//! it is. No variant holds a PIN or anything a card computed with a key.

use std::{fmt, io};

use crate::piv::Slot;

/// Why a reader or a card did not do what it was asked.
#[derive(Debug)]
pub enum Error {
    /// The reader's file failed.
    Io(io::Error),
    /// The reader was unplugged.
    Unplugged,
    /// No card is in the reader.
    NoCard,
    /// The card was taken out, or lost power, since it was started.
    Removed,
    /// The reader or the card took too long.
    Timeout,
    /// The reader refused, with its error code (bError).
    Reader(u8),
    /// The reader or the card answered against the rules, and how.
    Protocol(&'static str),
    /// Something this system does not work with, and what.
    Unsupported(&'static str),
    /// A PIN that is not of the form cards take. It was not sent.
    PinShape,
    /// The PIN was wrong, and so many tries are left.
    PinWrong(u8),
    /// No try of the PIN is left.
    PinBlocked,
    /// The card wants the PIN before it does this.
    PinNeeded,
    /// One try of the PIN is left and the caller did not say to spend it. It
    /// was not sent.
    LastTry,
    /// The card has no such object or application.
    NotFound,
    /// The certificate in this slot is compressed.
    Compressed(Slot),
    /// The certificate or public key in this slot cannot be read.
    Certificate(Slot),
    /// A caller's bytes have the wrong size for the key or the command.
    Input(&'static str),
    /// Any other status word of the card.
    Card(u16),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Error {
        match error.raw_os_error() {
            Some(libc::ENXIO) => Error::Unplugged,
            Some(libc::ETIMEDOUT) => Error::Timeout,
            _ if error.kind() == io::ErrorKind::TimedOut => Error::Timeout,
            _ => Error::Io(error),
        }
    }
}

impl std::error::Error for Error {}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(error) => {
                write!(f, "The card reader failed ({error}). Unplug it and plug it in again.")
            }
            Error::Unplugged => {
                f.write_str("The card reader was unplugged. Plug it in and try again.")
            }
            Error::NoCard => f.write_str("There is no card in the reader. Put your card in."),
            Error::Removed => f.write_str("The card was taken out. Put it back and try again."),
            Error::Timeout => {
                f.write_str("The card did not answer in time. Take it out and put it back.")
            }
            Error::Reader(code) => f.write_str(crate::ccid::reader_words(*code)),
            Error::Protocol(what) => {
                write!(
                    f,
                    "The card or reader answered wrongly: {what}. Take it out and put it back."
                )
            }
            Error::Unsupported(what) => write!(f, "This system cannot use {what}."),
            Error::PinShape => {
                f.write_str("A card's PIN is 6 to 8 characters, and a new one is digits only.")
            }
            Error::PinWrong(1) => f.write_str("Wrong PIN. One try is left."),
            Error::PinWrong(left) => write!(f, "Wrong PIN. {left} tries are left."),
            Error::PinBlocked => f.write_str(
                "The card's PIN is blocked. Unblock it with its PUK, using your card maker's tool.",
            ),
            Error::PinNeeded => {
                f.write_str("The card wants its PIN first. Enter it and try again.")
            }
            Error::LastTry => f.write_str(
                "One PIN try is left. Type the PIN carefully: a wrong one blocks the card.",
            ),
            Error::NotFound => f.write_str(
                "The card has no such key or application. Check that it is a PIV card with a key.",
            ),
            Error::Compressed(slot) => write!(
                f,
                "The certificate in slot {slot} is compressed, which this system cannot read. \
                 Load it without compression."
            ),
            Error::Certificate(slot) => write!(
                f,
                "The certificate in slot {slot} cannot be read. Load it onto the card again."
            ),
            Error::Input(what) => write!(f, "The card cannot take this: {what}."),
            Error::Card(sw) => write!(
                f,
                "The card refused (status {sw:04X}). Take it out, put it back and try again."
            ),
        }
    }
}
