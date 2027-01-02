// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A security key or card in place of the password (ADR 0990), on the
//! sign-in, the lock screen and the prompts for a password: the link under
//! the field that turns it into the field of the key's PIN, and back. authd
//! has the key asked, and its ticket is then given where the password would
//! have been.

use accounts::security_keys::words;
use session_screens::view::{Button, Field, Line, Mark};

use crate::prompts;
use crate::sessions::Number;

/// What is asked for in a password's field, with the key's in its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ByKey {
    /// The password.
    #[default]
    No,
    /// The PIN of a key.
    Pin,
    /// Nothing: authd has the key asked, which blinks.
    Asked,
}

/// What somebody proves who they are for, with a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyFor {
    /// The sign-in of the account of this name.
    SignIn(String),
    /// The unlock of this session.
    Unlock(Number),
    /// The answer to this prompt.
    Prompt(prompts::Key),
}

impl ByKey {
    /// The field that shows.
    pub fn field(self) -> Field {
        match self {
            ByKey::No => Field::Password,
            ByKey::Pin | ByKey::Asked => Field::KeyPin,
        }
    }

    /// The link under the field: to the key where the person has one, as
    /// `offered` says, and always back to the password.
    pub fn link(self, offered: bool) -> Option<Button> {
        match self {
            ByKey::No => offered.then_some(Button::UseSecurityKey),
            ByKey::Pin | ByKey::Asked => Some(Button::UseYourPassword),
        }
    }

    /// What to do now: the words for the key come once its PIN was typed, so
    /// that they are new on the screen when it blinks.
    pub fn line(self) -> Option<Line> {
        let (mark, words) = match self {
            ByKey::No => return None,
            ByKey::Pin => (Mark::Plain, words::FINGER),
            ByKey::Asked => (Mark::Wait, words::TOUCH),
        };
        Some(Line { mark, words: words.to_owned() })
    }

    /// What the link leads to.
    pub fn other(self) -> ByKey {
        match self {
            ByKey::No => ByKey::Pin,
            ByKey::Pin | ByKey::Asked => ByKey::No,
        }
    }
}
