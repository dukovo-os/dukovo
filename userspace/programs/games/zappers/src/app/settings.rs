// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Preferences window: playing, the look, the keys and the help with
//! playing, each on a page of its own. Every change acts at once, also in
//! the game that is under way.

use dukui::Choices;
use dukui::prelude::*;

use crate::preferences::{Action, MOUSE_SPEEDS, Preferences, PreferencesCommand};
use crate::rules::Help;

/// The width of a field for a key.
const KEY: f64 = 116.0;
/// How far from the start the words of a check box are.
const LABEL: f64 = 18.0;

/// A page of the preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub(crate) enum Section {
    /// How the ship is flown.
    #[default]
    Playing,
    /// How the sky looks.
    Look,
    /// The keys.
    Keys,
    /// What makes playing easier.
    Help,
}

fn icon(section: Section) -> &'static str {
    match section {
        Section::Playing => "input-gaming",
        Section::Look => "paint",
        Section::Keys => "input-keyboard",
        Section::Help => "accessibility",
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

fn muted(words: Text) -> Element<SettingsCommand> {
    text(words).color(Token::Muted).into_element()
}

impl PreferencesWindow {
    fn page(&self) -> Element<SettingsCommand> {
        let preferences = self.preferences.get();
        let title = text(self.section.label()).title();
        match self.section {
            Section::Playing => {
                let mouse = slider(preferences.mouse_speed, PreferencesCommand::MouseSpeed);
                let mouse = mouse.range(MOUSE_SPEEDS).step(10).said(percent).value_shown();
                col![
                    title,
                    form![choice(preferences.speed, PreferencesCommand::Speed).segmented(), mouse,],
                    muted(t!("speed-about")),
                    hold_to_fire(&preferences),
                ]
            }
            Section::Look => col![
                title,
                form![choice(preferences.effects, PreferencesCommand::Effects).segmented()],
                muted(t!("effects-about")),
                explained(
                    toggle(preferences.few_frames, PreferencesCommand::FewFrames),
                    t!("few-frames-about"),
                ),
            ],
            Section::Keys => col![
                title,
                keys(&preferences),
                muted(t!("keys-about")),
                hold_to_fire(&preferences),
                button(PreferencesCommand::FirstKeys).align_self(Align::Start),
            ],
            Section::Help => col![title, muted(t!("help-about")), help(&preferences)],
        }
    }
}

fn percent(percent: u8) -> Text {
    t!("percent", percent = percent)
}

fn hold_to_fire(preferences: &Preferences) -> Element<SettingsCommand> {
    explained(
        toggle(preferences.hold_to_fire, PreferencesCommand::HoldToFire),
        t!("hold-to-fire-about"),
    )
}

/// What makes playing easier.
fn help(preferences: &Preferences) -> Element<SettingsCommand> {
    let help = preferences.help;
    let speed = slider(help.speed, PreferencesCommand::GameSpeed).range(Help::SPEEDS);
    let ships = slider(help.ships, PreferencesCommand::Ships).range(Help::SHIPS);
    col![
        form![speed.step(10).said(percent).value_shown(), ships.step(1).value_shown()],
        explained(
            toggle(help.fire_by_itself, PreferencesCommand::FireByItself),
            t!("fire-by-itself-about"),
        ),
        explained(
            toggle(help.nothing_hits, PreferencesCommand::NothingHits),
            t!("nothing-hits-about"),
        ),
        explained(
            toggle(preferences.outlines, PreferencesCommand::Outlines),
            t!("outlines-about"),
        ),
    ]
    .spacing(14.0)
}

/// A check box with a sentence about it under its words.
fn explained(toggle: impl IntoElement<SettingsCommand>, about: Text) -> Element<SettingsCommand> {
    col![toggle, text(about).color(Token::Muted).padding(Inset::default().start(LABEL))]
        .spacing(1.0)
}

/// The two keys of each action, beside its name, or under it where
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
    let rows = Action::ALL.into_iter().map(|action| {
        let [first, second] = preferences.keys.places(action);
        let row = [
            name(text(action.label()).into_element()),
            field(preferences, action, false, first),
            field(preferences, action, true, second),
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
    action: Action,
    second: bool,
    key: Option<KeyCode>,
) -> Element<SettingsCommand> {
    let keys = preferences.keys.clone();
    let used_by = move |key| {
        let has = |other: &Action| *other != action && keys.places(*other).contains(&Some(key));
        Action::ALL.iter().find(|other| has(other)).map(|other| other.label())
    };
    let name = match second {
        false => t!("key-first-of", action = action.label()),
        true => t!("key-second-of", action = action.label()),
    };
    key_field(key, move |key| PreferencesCommand::Key { action, second, key })
        .first(preferences.keys.first_key(action, usize::from(second)))
        .used_by(used_by)
        .accessible_name(name)
}
