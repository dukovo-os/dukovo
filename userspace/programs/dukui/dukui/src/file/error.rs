// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FileError`], why a file call failed.

use std::fmt;
use std::io;

use super::FileErrorKind;
use crate::{Reason, Text};

/// Says why a file call failed. What a person reads is its [`Reason`]; `kind`
/// is what code matches on, and the system's own code is kept for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileError {
    kind: FileErrorKind,
    code: Option<i32>,
}

impl FileError {
    /// An error of `kind` that DukUI finds itself.
    pub(crate) fn of(kind: FileErrorKind) -> FileError {
        FileError { kind, code: None }
    }

    /// Why the call failed.
    #[must_use]
    pub fn kind(&self) -> FileErrorKind {
        self.kind
    }

    /// The kind of `io::Error` a [`FileHandle`](super::FileHandle) wraps
    /// this in.
    pub(super) fn into_io(self) -> io::Error {
        let kind = match self.code {
            Some(code) => io::Error::from_raw_os_error(code).kind(),
            None => match self.kind {
                FileErrorKind::NotFound => io::ErrorKind::NotFound,
                FileErrorKind::Denied => io::ErrorKind::PermissionDenied,
                FileErrorKind::Exists => io::ErrorKind::AlreadyExists,
                FileErrorKind::Full => io::ErrorKind::StorageFull,
                FileErrorKind::TooLarge => io::ErrorKind::FileTooLarge,
                _ => io::ErrorKind::Other,
            },
        };
        io::Error::new(kind, self)
    }
}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> FileError {
        if let Some(wrapped) = error.get_ref().and_then(|inner| inner.downcast_ref::<FileError>()) {
            return wrapped.clone();
        }
        FileError { kind: FileErrorKind::of(&error), code: error.raw_os_error() }
    }
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => io::Error::from_raw_os_error(code).fmt(f),
            None => write!(f, "the file call failed: {:?}", self.kind),
        }
    }
}

impl std::error::Error for FileError {}

impl Reason for FileError {
    fn reason(&self) -> Text {
        Text::message(match self.kind {
            FileErrorKind::NotFound => "dukui-file-not-found",
            FileErrorKind::Denied => "dukui-file-denied",
            FileErrorKind::Exists => "dukui-file-exists",
            FileErrorKind::Full => "dukui-file-full",
            FileErrorKind::Gone => "dukui-file-gone",
            FileErrorKind::TooLarge => "dukui-file-too-large",
            FileErrorKind::Damaged => "dukui-file-damaged",
            FileErrorKind::Newer => "dukui-file-newer",
            // A kind added later reads as any other until it has words.
            _ => "dukui-file-failed",
        })
    }
}

crate::recording::kept::own_record!(FileError { kind, code });

crate::recording::kept::own_variants!(FileErrorKind {
    NotFound,
    Denied,
    Exists,
    Full,
    Gone,
    TooLarge,
    Damaged,
    Newer,
    Other
});
