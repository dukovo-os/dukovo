// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the window shows the previews, which it remembers for the next time.
//! Whether it follows the code is not among it: a window that comes up with
//! the code of an hour ago would puzzle the person.

use dukui::prelude::*;

/// What is in the middle of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, CommandArg)]
pub enum View {
    /// One preview, alive.
    #[default]
    One,
    /// One preview in every variant at once.
    All,
    /// One preview, alive, and what the screen reader says of it.
    Reader,
    /// The golden pictures that the previews are not as any more.
    Differences,
}

/// What of the window is shown.
#[derive(Clone, Debug, PartialEq, Stored, Settings)]
#[stored(name = "viewing")]
#[settings(prefix = "viewing")]
pub struct Viewing {
    /// What is in the middle.
    #[setting(
        bind("Ctrl+1", View::One),
        bind("Ctrl+2", View::All),
        bind("Ctrl+3", View::Reader),
        bind("Ctrl+4", View::Differences)
    )]
    pub view: View,
    /// Whether the list of the previews is shown.
    #[setting(shortcut = "F9")]
    pub list: bool,
    /// Whether what they are shown with is.
    #[setting(shortcut = "Shift+F9")]
    pub panel: bool,
    /// Whether what a game's frame drew again is marked in the picture.
    #[setting()]
    pub redrawn: bool,
}

impl Default for Viewing {
    fn default() -> Viewing {
        Viewing { view: View::default(), list: true, panel: true, redrawn: false }
    }
}
