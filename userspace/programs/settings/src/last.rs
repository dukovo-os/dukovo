// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page used last, which the window opens on: Settings' own to
//! remember, in its data folder, and not one of the settings.

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands};

/// The page used last.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "last")]
pub struct Last {
    /// Its ID; empty before there was one.
    pub page: String,
}

/// The person went to the page with this ID.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WentTo(pub &'static str);

impl Commands for WentTo {
    fn id(&self) -> &'static str {
        "last.went-to"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for WentTo {
    type Model = Last;
}

impl Model for Last {
    type Command = WentTo;

    fn run(&mut self, WentTo(page): WentTo, _cx: &mut ModelCx<Last>) {
        page.clone_into(&mut self.page);
    }
}
