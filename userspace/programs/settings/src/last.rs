// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Settings remembers for itself, in its data folder, and which is not
//! one of the settings: the page used last, which the window opens on, and the pages that Home names.

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands};

/// What is remembered.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "last")]
pub struct Last {
    /// The ID of the page used last; empty before there was one.
    pub page: String,
    /// The IDs of the pages used last but Home, the newest first.
    pub recent: Vec<String>,
}

/// How many pages Home names.
const RECENT: usize = 4;

/// What there is to remember.
#[derive(Clone, Debug, PartialEq)]
pub enum Remember {
    /// The person went to the page with this ID.
    WentTo(&'static str),
    /// The person has the pages used last forgotten.
    Forget,
}

impl Commands for Remember {
    fn id(&self) -> &'static str {
        match self {
            Remember::WentTo(_) => "last.went-to",
            Remember::Forget => "last.forget",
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
            Remember::WentTo(page) => {
                page.clone_into(&mut self.page);
                if page != crate::pages::home::ID {
                    self.recent.retain(|recent| recent != page);
                    self.recent.insert(0, page.to_owned());
                    self.recent.truncate(RECENT);
                }
            }
            Remember::Forget => self.recent.clear(),
        }
    }
}
