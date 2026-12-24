// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Settings remembers for itself, in its data folder, and which is not
//! one of the settings: the page used last, which the window opens on, and
//! the theme that high contrast took the place of, which comes back when the
//! person takes it off, also in a window opened later.

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands};

/// What is remembered.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "last")]
pub struct Last {
    /// The ID of the page used last; empty before there was one.
    pub page: String,
    /// The word of the theme before high contrast; empty where none is
    /// known.
    pub theme_before: String,
}

/// What there is to remember.
#[derive(Clone, Debug, PartialEq)]
pub enum Remember {
    /// The person went to the page with this ID.
    WentTo(&'static str),
    /// High contrast takes the place of this theme.
    Replaced(String),
}

impl Commands for Remember {
    fn id(&self) -> &'static str {
        match self {
            Remember::WentTo(_) => "last.went-to",
            Remember::Replaced(_) => "last.replaced",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for Remember {
    type Model = Last;
}

impl Model for Last {
    type Command = Remember;

    fn run(&mut self, command: Remember, _cx: &mut ModelCx<Last>) {
        match command {
            Remember::WentTo(page) => page.clone_into(&mut self.page),
            Remember::Replaced(theme) => self.theme_before = theme,
        }
    }
}
