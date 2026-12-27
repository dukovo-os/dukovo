// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person picks from in the menus of the foot, as the values of the
//! commands.

use dukui::document::LineEnding;
use dukui::prelude::*;

/// How deep a level of indentation goes, for the menu.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// A tab.
    Tabs,
    /// Two spaces.
    Two,
    /// Four spaces.
    Four,
}

impl From<Level> for Indent {
    fn from(level: Level) -> Indent {
        match level {
            Level::Tabs => Indent::Tabs,
            Level::Two => Indent::Spaces(2),
            Level::Four => Indent::Spaces(4),
        }
    }
}

/// How the lines of a file end.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// With a line feed, as on Dukovo, Linux and the Mac.
    Feed,
    /// With a carriage return and a line feed, as on Windows.
    Both,
}

impl From<Ends> for LineEnding {
    fn from(ends: Ends) -> LineEnding {
        match ends {
            Ends::Feed => LineEnding::Lf,
            Ends::Both => LineEnding::CrLf,
        }
    }
}

/// An encoding, by the name that [`file::code`](crate::file::code) has for
/// it.
#[derive(CommandArg, Clone, Debug, PartialEq, Eq)]
pub struct Code(pub String);
