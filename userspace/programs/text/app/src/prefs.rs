// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person chooses in Preferences (drawing 07), kept in `prefs.toml`
//! in the app's data folder and shared by every window.

use dukui::prelude::*;

/// Where a file opens.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpensIn {
    /// As a tab of the window that was in front last.
    #[default]
    Tab,
    /// In a window of its own.
    Window,
}

/// The letters of text and Markdown.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Letters {
    /// Those of code, which are all as wide.
    #[default]
    Code,
    /// Those of the windows.
    Window,
}

/// How much space there is between lines.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lines {
    /// Less, for more lines in the window.
    Close,
    /// As the font has it.
    #[default]
    Normal,
    /// More, for lines that are easier to follow.
    Wide,
}

impl Lines {
    /// How many times as high as the font's own the lines are.
    #[must_use]
    pub fn times(self) -> f32 {
        match self {
            Lines::Close => 0.85,
            Lines::Normal => 1.0,
            Lines::Wide => 1.3,
        }
    }
}

/// What the person chose.
#[derive(Stored, Settings, Clone, Debug, PartialEq)]
#[stored(name = "prefs")]
#[settings(prefix = "text-prefs")]
pub struct Prefs {
    /// How high the letters are, in logical pixels, which windows call
    /// points.
    #[setting(range = 8..=32, not_scriptable)]
    pub size: u8,
    /// Which letters text and Markdown have.
    #[setting(not_scriptable)]
    pub prose: Letters,
    /// How much space there is between lines.
    #[setting(not_scriptable)]
    pub lines: Lines,
    /// Whether a file opens in a tab or in a window of its own.
    #[setting(not_scriptable)]
    pub opens_in: OpensIn,
    /// Whether what was open comes back when the editor is started again.
    #[setting(not_scriptable)]
    pub brings_back: bool,
    /// Whether a save takes out spaces at the ends of lines.
    #[setting(not_scriptable)]
    pub trims: bool,
    /// Whether a save ends the file with a line break.
    #[setting(not_scriptable)]
    pub ends_with_break: bool,
    /// Whether settings files are checked while the person writes.
    #[setting(not_scriptable)]
    pub checks: bool,
    /// Whether resting on a setting says what it does.
    #[setting(not_scriptable)]
    pub explains: bool,
    /// Whether brackets and quotes close by themselves.
    #[setting(not_scriptable)]
    pub pairs: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            size: 13,
            prose: Letters::Code,
            lines: Lines::Normal,
            opens_in: OpensIn::Tab,
            brings_back: true,
            trims: false,
            ends_with_break: false,
            checks: true,
            explains: true,
            pairs: true,
        }
    }
}
