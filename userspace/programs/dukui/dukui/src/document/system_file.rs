// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`SystemFile`]: what an app knows of a file that a program of the system
//! reads (section 21.4 of the design), so that a mistake in it is found
//! before it is saved and the person hears what is to be done after.

use crate::{FileCheck, Text};

/// What is known of a document's file as one that a program reads, such as
/// the settings of a service. A document gives it by
/// [`Document::system_file`](crate::Document::system_file).
///
/// Such a file is saved only as the person says so. DukUI has the program
/// check it first, asks before what the program cannot use is saved, and says
/// afterwards what is still to be done.
///
/// ```ignore
/// SystemFile::new()
///     .checked_by(FileCheck::Sshd)
///     .then(t!("ssh-after"))
///     .command("dkv service restart sshd")
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemFile {
    pub(super) check: Option<FileCheck>,
    pub(super) after: Option<Text>,
    pub(super) command: Option<String>,
}

impl SystemFile {
    /// A file of which nothing more is known.
    #[must_use]
    pub fn new() -> SystemFile {
        SystemFile::default()
    }

    /// Has the program that reads the file look at it before it is saved.
    #[must_use]
    pub fn checked_by(self, check: FileCheck) -> SystemFile {
        SystemFile { check: Some(check), ..self }
    }

    /// What is said once the file is saved: that it is, and what is still to
    /// be done, as "Saved. The service takes it up when it starts again."
    #[must_use]
    pub fn then(self, words: impl Into<Text>) -> SystemFile {
        SystemFile { after: Some(words.into()), ..self }
    }

    /// The command that does it, which the person can copy.
    #[must_use]
    pub fn command(self, command: impl Into<String>) -> SystemFile {
        SystemFile { command: Some(command.into()), ..self }
    }
}
