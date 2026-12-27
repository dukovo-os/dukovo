// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app's `main` returns when the app cannot start or cannot go on
//! (section 25.2 of the design): a message for a person, and a cause for a
//! developer.
//!
//! Rust's runtime prints the `Debug` form of an error `main` returns to
//! standard error, so [`Error`]'s `Debug` prints the message, then the
//! cause on the next line, never a struct dump. `App::launch` writes the
//! same two parts to the system's log before it returns (`crate::app`),
//! since an app started from the Super menu has no terminal to show them.

use std::fmt;

use crate::i18n::Translations;
use crate::{FileError, Reason};

/// What `main` returns: `fn main() -> dukui::Result`.
pub type Result<T = (), E = Error> = std::result::Result<T, E>;

/// Why an app cannot start or cannot go on, or why a notification was
/// not taken.
#[derive(Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
    cause: String,
}

impl Error {
    /// An error that tells a person `message` and a developer `cause`.
    pub(crate) fn new(message: impl Into<String>, cause: impl fmt::Display) -> Error {
        Error { message: message.into(), cause: cause.to_string() }
    }

    /// What went wrong, for a person.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Why, for a developer.
    #[must_use]
    pub fn cause(&self) -> &str {
        &self.cause
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl fmt::Debug for Error {
    /// The message, and the cause on the next line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\n{}", self.message, self.cause)
    }
}

impl std::error::Error for Error {}

impl From<FileError> for Error {
    /// For the `?` of a `main` that reads and writes the app's files.
    fn from(error: FileError) -> Error {
        Error::new(Translations::english().format(&error.reason()), error)
    }
}

crate::recording::kept::own_record!(Error { message, cause });

#[cfg(test)]
mod tests {
    use super::Error;
    use crate::FileError;

    #[test]
    fn what_main_prints_is_the_message_then_the_cause() {
        let error =
            Error::new("Counter cannot start: there is no desktop", "WAYLAND_DISPLAY is unset");
        assert_eq!(
            format!("{error:?}"),
            "Counter cannot start: there is no desktop\nWAYLAND_DISPLAY is unset"
        );
        assert_eq!(error.to_string(), "Counter cannot start: there is no desktop");
    }
    #[test]
    fn a_file_that_cannot_be_written_ends_main_with_why() {
        let error = Error::from(FileError::from(std::io::Error::from_raw_os_error(28)));
        assert_eq!(error.message(), "The disk is full.");
        assert!(error.cause().contains("os error 28"), "{error:?}");
    }
}
