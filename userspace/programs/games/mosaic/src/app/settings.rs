// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Preferences window: playing, the look and the keys, each on a page of
//! its own. Every change acts at once.

use dukui::Choices;
use dukui::prelude::*;

use crate::preferences::{Act, Preferences, PreferencesCommand};

/// The width of a field for a key.
const KEY: f64 = 116.0;
/// How far from the start the words of a check box are.
const LABEL: f64 = 18.0;

/// A page of the preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub(crate) enum Section {
    /// What a press does.
    #[default]
    Playing,
    /// How the board looks.
    Look,
    /// The keys for the board.
    Keys,
}

fn icon(section: Section) -> &'static str {
    match section {
        Section::Playing => "input-gaming",
        Section::Look => "paint",
        Section::Keys => "input-keyboard",
    }
}

/// The window.
pub(crate) struct PreferencesWindow {
    preferences: Shared<Preferences>,
    section: Section,
}

impl PreferencesWindow {
    /// The window with the page `section` open.
    pub(crate) fn at(section: Section) -> PreferencesWindow {
        PreferencesWindow { preferences: Shared::of_app(), section }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "settings", uses(PreferencesCommand))]
pub(crate) enum SettingsCommand {
    /// Shows a page of the preferences.
    #[command(view)]
    Show(Section),
}

impl Component for PreferencesWindow {
    type Command = SettingsCommand;

    fn view(&self) -> Element<SettingsCommand> {
        let rows =
            Section::all().iter().map(|&section| nav_item(icon(section), section.label(), section));
        nav_pane(&self.section, SettingsCommand::Show, rows)
            .beside(self.page().spacing(14.0))
            .model(&self.preferences)
            .window_title(t!("settings-window"))
    }

    fn run(&mut self, command: SettingsCommand, _: &mut Cx<PreferencesWindow>) {
        match command {
            SettingsCommand::Show(section) => self.section = section,
        }
    }
}

impl PreferencesWindow {
    fn page(&self) -> Element<SettingsCommand> {
        let preferences = self.preferences.get();
        let title = text(self.section.label()).title();
        let muted = |words: Text| text(words).color(Token::Muted);
        match self.section {
            Section::Playing => col![
                title,
                explained(
                    toggle(preferences.flag_mode, PreferencesCommand::FlagMode),
                    t!("flag-mode-about"),
                ),
                muted(t!("playing-about")),
            ],
            Section::Look => col![
                title,
                explained(
                    toggle(preferences.picture, PreferencesCommand::Picture),
                    t!("picture-about"),
                ),
                form![choice(preferences.effects, PreferencesCommand::Effects).segmented()],
                muted(t!("effects-about")),
            ],
            Section::Keys => col![
                title,
                keys(&preferences),
                muted(t!("keys-about")),
                button(PreferencesCommand::FirstKeys).align_self(Align::Start),
            ],
        }
    }
}

/// A check box with a sentence about it under its words.
fn explained(toggle: impl IntoElement<SettingsCommand>, about: Text) -> Element<SettingsCommand> {
    col![toggle, text(about).color(Token::Muted).padding(Inset::default().start(LABEL))]
        .spacing(1.0)
}

/// The two keys of each thing they do, beside its name, or under it where
/// long words or large ones leave no room for that.
fn keys(preferences: &Preferences) -> Element<SettingsCommand> {
    let key = Length::Fixed(KEY);
    first_fit([
        keys_in(preferences, &[Length::Shrink, key, key]),
        keys_in(preferences, &[key, key]),
    ])
}

/// The keys in these `columns`. In two of them a name has a line of its own.
fn keys_in(preferences: &Preferences, columns: &[Length]) -> Element<SettingsCommand> {
    let name = |name: Element<SettingsCommand>| name.span(4 - columns.len(), 1);
    let title = |words: Text| text(words).caption().into_element();
    let head = [name(Element::empty()), title(t!("keys-first")), title(t!("keys-second"))];
    let head = head.map(|cell| cell.cell_align(Align::Center));
    let rows = Act::ALL.into_iter().map(|act| {
        let [first, second] = preferences.keys.places(act);
        let row = [
            name(text(act.label()).into_element()),
            field(preferences, act, false, first),
            field(preferences, act, true, second),
        ];
        row.map(|cell| cell.cell_align(Align::Baseline))
    });
    grid(columns.iter().copied())
        .rows(std::iter::once(head).chain(rows))
        .spacing(Space::Unrelated)
        .line_spacing(Space::Tight)
}

fn field(
    preferences: &Preferences,
    act: Act,
    second: bool,
    key: Option<KeyCode>,
) -> Element<SettingsCommand> {
    let keys = preferences.keys.clone();
    let used_by = move |key| {
        let has = |other: &Act| *other != act && keys.places(*other).contains(&Some(key));
        Act::ALL.iter().find(|other| has(other)).map(|other| other.label())
    };
    let name = match second {
        false => t!("key-first-of", act = act.label()),
        true => t!("key-second-of", act = act.label()),
    };
    key_field(key, move |key| PreferencesCommand::Key { act, second, key })
        .first(preferences.keys.first_key(act, usize::from(second)))
        .used_by(used_by)
        .accessible_name(name)
}
