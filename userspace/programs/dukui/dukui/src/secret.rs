// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Secret`]: the text of a password, a token or any other value that
//! must not reach a log, a screen or the clipboard by accident (section
//! 10.1 of the design).
//!
//! A secret prints nothing of itself, compares in time that does not
//! depend on where two secrets first differ, and overwrites its text when
//! it is dropped. The only way to read it is
//! [`expose_secret`](Secret::expose_secret), a name that stands out in
//! review.
//!
//! A command that people see may carry one, as its value or beside others:
//! `#[derive(Commands)]` finds the field by its type's name and keeps the
//! command from scripts, clients and pages. A client that calls it by its ID
//! is told to have the person type it. A recording keeps an empty secret in
//! its place, and so does an undo step in the command it is named by;
//! `cx.undo` takes no command that carries one.

use std::fmt;
use std::hint::black_box;

use crate::context;
use crate::folder::{FolderType, TypeRef, Types};

/// A secret text, such as the value of a [`password_field`](crate::password_field).
///
/// `Clone` and `PartialEq` are there for commands, which hold a secret
/// beside their other fields; `Debug` shows that there is one, never what
/// it says.
///
/// A command with a label carries one in a field of its own:
///
/// ```
/// use dukui::prelude::*;
///
/// #[derive(Commands)]
/// enum DiskCommand {
///     /// Sets the passphrase that the disk is to be opened with.
///     Passphrase(Secret),
/// }
///
/// let typed = DiskCommand::Passphrase(Secret::new("correct horse"));
/// assert_eq!(format!("{typed:?}"), "Passphrase(Secret(..))");
/// assert!(typed.attributes().not_scriptable);
/// ```
///
/// It is no `CommandArg`, so no other type that a script or a client can
/// give holds one, and no answer to them does:
///
/// ```compile_fail,E0277
/// #[derive(Clone, Debug, PartialEq, dukui::CommandArg)]
/// struct Account {
///     name: String,
///     password: dukui::Secret,
/// }
/// ```
#[derive(Default)]
pub struct Secret {
    text: String,
}

impl Secret {
    /// A secret holding `text`: a test's password, a token from
    /// `cx.authenticate` or an app password.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Secret {
        Secret { text: text.into() }
    }

    /// The secret's text, for the app's own library to use: a task that
    /// signs in hands it over and lets it go.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.text
    }

    /// Whether the secret is empty, which says nothing of what it holds.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

impl Clone for Secret {
    /// A copy with a text of its own; but an empty one in a command that an
    /// undo step is named by, which the window keeps after the command ran.
    fn clone(&self) -> Secret {
        if context::is_naming() { Secret::default() } else { Secret::new(self.text.clone()) }
    }
}

/// The name of its type in the commands folder, by which a build tells the
/// commands that only the person can give their arguments.
impl FolderType for Secret {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("secret")
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl PartialEq for Secret {
    /// Compares every byte of the shorter text whatever they hold, so the
    /// time it takes does not tell where the two differ.
    fn eq(&self, other: &Secret) -> bool {
        let (ours, theirs) = (self.text.as_bytes(), other.text.as_bytes());
        let differing = ours.iter().zip(theirs).fold(0_u8, |seen, (a, b)| seen | (a ^ b));
        ours.len() == theirs.len() && black_box(differing) == 0
    }
}

impl Eq for Secret {}

impl Drop for Secret {
    /// Overwrites the text. `black_box` keeps the compiler from removing
    /// the writes as dead stores; a copy made while the text grew is the
    /// allocator's, which safe code cannot reach.
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.text).into_bytes();
        bytes.fill(0);
        black_box(&bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn a_secret_prints_nothing_of_its_text() {
        let secret = Secret::new("hunter2");
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        assert_eq!(format!("{secret:#?}"), "Secret(..)");
    }

    #[test]
    fn the_text_is_read_only_by_its_exposing_name() {
        assert_eq!(Secret::new("hunter2").expose_secret(), "hunter2");
        assert_eq!(Secret::default().expose_secret(), "");
        assert!(Secret::default().is_empty());
        assert!(!Secret::new("x").is_empty());
    }

    #[test]
    fn secrets_are_equal_when_their_texts_are() {
        assert_eq!(Secret::new("abc"), Secret::new("abc"));
        assert_ne!(Secret::new("abc"), Secret::new("abd"));
        assert_ne!(Secret::new("abc"), Secret::new("abcd"));
        assert_ne!(Secret::new("abcd"), Secret::new("abc"));
        assert_eq!(Secret::default(), Secret::new(""));
    }

    #[test]
    fn a_clone_holds_the_same_text_and_outlives_the_original() {
        let secret = Secret::new("hunter2");
        let copy = secret.clone();
        drop(secret);
        assert_eq!(copy.expose_secret(), "hunter2");
    }
}
