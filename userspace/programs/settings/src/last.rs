// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Settings remembers for itself, in its data folder, and which is not
//! one of the settings: the page used last, which the window opens on.

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands};

/// What is remembered.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "last")]
pub struct Last {
    /// The ID of the page used last; empty before there was one.
    pub page: String,
}

/// What there is to remember.
#[derive(Clone, Debug, PartialEq)]
pub enum Remember {
    /// The person went to the page with this ID.
    WentTo(&'static str),
}

impl Commands for Remember {
    fn id(&self) -> &'static str {
        "last.went-to"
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
        let Remember::WentTo(page) = command;
        page.clone_into(&mut self.page);
    }
}
