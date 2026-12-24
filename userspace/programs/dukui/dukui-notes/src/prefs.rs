// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notes app's preferences and their window (appendix A.2): a stored
//! `Settings` model, kept in `prefs.toml`, and a form of its commands.

use dukui::prelude::*;

use crate::order::NoteOrder;

// ANCHOR: stored-setting
/// The notes app's preferences, shared by every window.
#[derive(Stored, Settings, Clone)]
#[stored(name = "prefs")]
#[settings(prefix = "prefs")]
pub struct NotesPrefs {
    /// How the list of notes is sorted.
    #[setting(bind("Ctrl+1", NoteOrder::Changed), bind("Ctrl+2", NoteOrder::Title))]
    pub order: NoteOrder,

    /// Whether the list shows the day each note last changed.
    pub show_dates: bool,

    /// How many lines of each note's text the list shows.
    #[setting(range = 0..=3)]
    pub preview_lines: u8,
}

impl Default for NotesPrefs {
    fn default() -> Self {
        NotesPrefs { order: NoteOrder::Changed, show_dates: true, preview_lines: 1 }
    }
}
// ANCHOR_END: stored-setting

/// The Preferences window has no commands of its own: its controls send the
/// settings' commands.
#[derive(Commands)]
#[commands(uses(NotesPrefsCommand))]
pub enum PrefsWindowCommand {}

/// The Preferences window: one control for each preference.
pub struct PrefsWindow {
    prefs: Shared<NotesPrefs>,
}

impl PrefsWindow {
    pub fn new() -> PrefsWindow {
        PrefsWindow { prefs: Shared::of_app() }
    }
}

// ANCHOR: form
impl Component for PrefsWindow {
    type Command = PrefsWindowCommand;

    fn view(&self) -> Element<PrefsWindowCommand> {
        let prefs = self.prefs.get();
        form![
            choice(prefs.order, NotesPrefsCommand::Order),
            toggle(prefs.show_dates, NotesPrefsCommand::ShowDates),
            stepper(prefs.preview_lines, NotesPrefsCommand::PreviewLines),
        ]
        .padding(Space::Margin)
        .window_title(t!("prefs-title"))
    }

    fn run(&mut self, command: PrefsWindowCommand, _cx: &mut Cx<PrefsWindow>) {
        match command {}
    }
}
// ANCHOR_END: form
