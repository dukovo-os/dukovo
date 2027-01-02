// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a platform tells an app of its global shortcuts: the keys that
//! work from anywhere, in any program (section 9.9 of the design).
//!
//! The app proposes a key for a command ([`crate::Platform::propose_shortcut`])
//! and the window server decides: the person may choose another key or
//! none, and some keys belong to the desktop. What it decided and what
//! the person presses afterward arrive as [`Event::Shortcut`](crate::Event::Shortcut).

/// Why a command has no global shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The key does not name one chord.
    InvalidKey,
    /// The key has no Ctrl, Alt or Super, so it is typed with.
    Types,
    /// The window server or the desktop keeps the key.
    Kept,
    /// Another program holds the key.
    Taken,
    /// The person did not allow a shortcut for the command.
    Declined,
    /// The platform cannot give one: the program is no app, or the
    /// window server has no global shortcuts.
    Unavailable,
}

/// What a platform tells of one command's global shortcut, and of a command
/// that the person runs from Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// The command has the key, which is the proposed one or the one the
    /// person chose in its place.
    Has {
        /// The command's ID.
        command: String,
        /// The key, written as modifiers and key: `Ctrl+Alt+Space`.
        key: String,
    },
    /// The command has no key.
    Lacks {
        /// The command's ID.
        command: String,
        /// Why.
        why: Why,
    },
    /// The key of the command went down.
    Pressed(String),
    /// The key of the command, or one of its modifiers, was let go.
    Released(String),
    /// The person pressed the button of the command on the app's page in
    /// Settings. The command was proposed or not.
    Run(String),
}
