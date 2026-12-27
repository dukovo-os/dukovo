// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Preferences window: how the cards are played and how they look, on
//! one page. Every change acts at once.

use dukui::prelude::*;

use crate::preferences::{Preferences, PreferencesCommand};

/// How far from the start the words of a check box are.
const LABEL: f64 = 18.0;

/// The window.
pub(crate) struct PreferencesWindow {
    preferences: Shared<Preferences>,
}

impl PreferencesWindow {
    pub(crate) fn new() -> PreferencesWindow {
        PreferencesWindow { preferences: Shared::of_app() }
    }
}

/// The window has no commands of its own.
#[derive(Commands)]
#[commands(prefix = "settings", uses(PreferencesCommand))]
pub(crate) enum SettingsCommand {}

impl Component for PreferencesWindow {
    type Command = SettingsCommand;

    fn view(&self) -> Element<SettingsCommand> {
        let preferences = self.preferences.get();
        let content = col![
            text(t!("settings-title")).title(),
            toggle(preferences.one_click, PreferencesCommand::OneClick),
            explained(
                toggle(preferences.tells_lost, PreferencesCommand::TellsLost),
                t!("tells-lost-about"),
            ),
            toggle(preferences.four_colors, PreferencesCommand::FourColors),
            explained(
                toggle(preferences.finishes, PreferencesCommand::Finishes),
                t!("finishes-about"),
            ),
            form![choice(preferences.effects, PreferencesCommand::Effects).segmented()],
            text(t!("effects-about")).color(Token::Muted),
        ];
        scroll(content.spacing(14.0))
            .around(Inset::page())
            .model(&self.preferences)
            .window_title(t!("settings-window"))
    }

    fn run(&mut self, command: SettingsCommand, _: &mut Cx<PreferencesWindow>) {
        match command {}
    }
}

/// A check box with a sentence about it under its words.
fn explained(toggle: impl IntoElement<SettingsCommand>, about: Text) -> Element<SettingsCommand> {
    col![toggle, text(about).color(Token::Muted).padding(Inset::of(0.0, 0.0).start(LABEL))]
        .spacing(1.0)
}
