// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Commands that Rust's types do not know: an ID and encoded arguments
//! (sections 27.5 and 41 of the design). A script, a client and an app in
//! another language send a command so, and this is the Rust form of it.
//!
//! [`Command::of`] encodes a command that an app's enum holds, and
//! [`Command::read`] makes one of that enum again. Two commands are equal
//! exactly when their IDs and their bytes are, since a value has one
//! encoding.
//!
//! The module is a preview, behind the `unstable-dynamic` feature: it may
//! change in any minor version (section 40.3).
//!
//! ```
//! use dukui::dynamic;
//!
//! #[derive(dukui::Commands)]
//! #[commands(prefix = "canvas")]
//! enum CanvasCommand {
//!     /// Sets how much of the canvas is seen.
//!     SetZoom(u32),
//! }
//!
//! let sent = dynamic::Command::of(&CanvasCommand::SetZoom(150))?;
//! assert_eq!(sent.id(), "canvas.set-zoom");
//! // A map of one field, `value`, whose value is 150.
//! assert_eq!(sent.args(), b"\xa1\x65value\x18\x96");
//! assert_eq!(sent.read::<CanvasCommand>(), Some(Ok(CanvasCommand::SetZoom(150))));
//! # Ok::<(), dynamic::EncodeError>(())
//! ```

use std::fmt;

use serde::Deserializer;

use crate::Commands;
use crate::encoding::{self, Diagnostic};

pub use crate::encoding::{DecodeError, EncodeError};

/// A command as its ID and its encoded arguments.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Command {
    id: String,
    args: Vec<u8>,
}

impl Command {
    /// The command `id` with the arguments `args` encode, which come from
    /// outside the app: [`read`](Command::read) checks them.
    #[must_use]
    pub fn new(id: impl Into<String>, args: impl Into<Vec<u8>>) -> Command {
        Command { id: id.into(), args: args.into() }
    }

    /// `command`, encoded.
    ///
    /// # Errors
    ///
    /// When `command` is internal, holds NaN, or holds more than a reader
    /// takes.
    pub fn of<C: Commands>(command: &C) -> Result<Command, EncodeError> {
        let args = encoding::write_with(|to| command.write_args(to))?;
        Ok(Command { id: command.id().to_owned(), args })
    }

    /// The command `id` of the group `C`, with the arguments that `from`
    /// holds in the form for people and clients, such as a client's JSON.
    /// None when the group has no such command, or keeps it internal.
    ///
    /// # Errors
    ///
    /// When `from` does not hold the command's arguments.
    pub fn from_args<'de, C: Commands, D: Deserializer<'de>>(
        id: &str,
        from: D,
    ) -> Option<Result<Command, D::Error>> {
        let command = match C::read_args(id, from)? {
            Ok(command) => command,
            Err(why) => return Some(Err(why)),
        };
        Some(Command::of(&command).map_err(serde::de::Error::custom))
    }

    /// The command's ID, `note.set-pinned`.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The command's arguments: the encoding of the record of their names.
    #[must_use]
    pub fn args(&self) -> &[u8] {
        &self.args
    }

    /// This command as one of the group `C`, or none when the group has no
    /// such command, or keeps it internal.
    ///
    /// # Errors
    ///
    /// When the bytes are not the encoding of the command's arguments.
    #[must_use]
    pub fn read<C: Commands>(&self) -> Option<Result<C, DecodeError>> {
        // `read_args` says that the group does not have the command before
        // it reads a byte, so it is asked with none first.
        let known = encoding::read_with(&[], |from| Ok(C::read_args(&self.id, from).is_some()));
        let missing = || Err(DecodeError::Trailing);
        (known == Ok(true)).then(|| {
            encoding::read_with(&self.args, |from| {
                C::read_args(&self.id, from).unwrap_or_else(missing)
            })
        })
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.id, Diagnostic(&self.args))
    }
}

/// Why a command given by its ID was not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendError {
    /// No model of the app and no component of its window has the command,
    /// or it is internal.
    NoSuchCommand,
    /// Its arguments are not what the command takes.
    Arguments(DecodeError),
    /// The app refuses it, for this reason in the person's language.
    Refused(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::NoSuchCommand => f.write_str("the app has no such command"),
            SendError::Arguments(why) => write!(f, "its arguments do not fit: {why}"),
            SendError::Refused(why) => write!(f, "the app refuses it: {why}"),
        }
    }
}

impl std::error::Error for SendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SendError::Arguments(why) => Some(why),
            SendError::NoSuchCommand | SendError::Refused(_) => None,
        }
    }
}

#[cfg(test)]
mod tests;
