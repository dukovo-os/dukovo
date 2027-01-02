// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors and theme: dark, light or high contrast, the window color and its
//! strength, transparency, the size of bars and words, and motion. The theme
//! can go by the time of day, light from one hour and dark from another.
//! High contrast has colors of its own, so what colors the windows is dimmed
//! in it.

use dukui::Attributes;
use dukui::prelude::*;
use serde_json::json;

use super::display::half_hours;
use super::{Group, Page};
use crate::ai::{Ai, Can};
use crate::key::Key::{self, Windows};
use crate::rows::{Row, choice, heading, named_swatches, own, slider};
use crate::store::{Changes, Store, StoreCommand};

const THEME: Key = Windows("look.theme");
const LIGHT_FROM: Key = Windows("look.light_from");
const DARK_FROM: Key = Windows("look.dark_from");

/// The hours of the theme by the time of day where neither file says.
const MORNING: &str = "07:00";
const EVENING: &str = "19:00";

pub(super) const PAGE: Page = Page {
    id: "colors",
    group: Group::Personalize,
    title: || t!("colors"),
    words: || t!("colors-words"),
    rows,
    ..Page::PLAIN
};

/// The window colors that the built-in theme names (windowd.json(5)), with
/// the color of each as it has it.
fn window_colors() -> [(&'static str, dukui::Text, &'static str); 8] {
    [
        ("sky", t!("color-sky"), "#3A87C8"),
        ("twilight", t!("color-twilight"), "#27508C"),
        ("steel", t!("color-steel"), "#5A6B80"),
        ("lagoon", t!("color-lagoon"), "#1F8A8A"),
        ("fern", t!("color-fern"), "#3F7F45"),
        ("duke", t!("color-duke"), "#C2571A"),
        ("orchid", t!("color-orchid"), "#7A4E9E"),
        ("graphite", t!("color-graphite"), "#3A3F46"),
    ]
}

/// Whether the theme is high contrast, and what says why that dims a row.
pub(super) fn in_contrast(store: &Store) -> Option<Text> {
    (store.value(THEME) == "high-contrast").then(|| t!("no-color-in-contrast"))
}

fn by_time(store: &Store) -> bool {
    store.value(THEME) == "by-time"
}

fn rows() -> Vec<Row> {
    vec![
        heading(t!("colors-heading")),
        choice(
            THEME,
            t!("theme"),
            [
                ("dark", t!("theme-dark")),
                ("light", t!("theme-light")),
                ("high-contrast", t!("theme-high-contrast")),
                ("by-time", t!("theme-by-time")),
            ],
        )
        .across()
        .also(t!("also-theme"))
        .ai(Ai::Change),
        own("theme-hours", [LIGHT_FROM, DARK_FROM], Hours::new)
            .words(t!("light-from"))
            .words(t!("dark-from"))
            .only_with(by_time)
            .ai(Ai::Read)
            .lets(LIGHT_FROM, t!("light-from"), Can::Time(MORNING), Ai::Change)
            .lets(DARK_FROM, t!("dark-from"), Can::Time(EVENING), Ai::Change),
        heading(t!("windows-heading")),
        named_swatches(Windows("look.color"), t!("window-color"), window_colors(), "twilight")
            .dimmed(in_contrast)
            .ai(Ai::Change),
        slider(Windows("look.intensity"), t!("strength"))
            .ends(t!("faint"), t!("strong"))
            .dimmed(in_contrast)
            .ai(Ai::Change),
        choice(
            Windows("look.transparency"),
            t!("transparency"),
            [("full", t!("transparency-full")), ("reduced", t!("transparency-reduced"))],
        )
        .across()
        .dimmed(in_contrast)
        .also(t!("also-transparency"))
        .ai(Ai::Change),
        heading(t!("size-and-motion")),
        choice(
            Windows("look.size"),
            t!("bars-and-words"),
            [
                ("normal", t!("size-normal")),
                ("larger", t!("size-larger")),
                ("largest", t!("size-largest")),
            ],
        )
        .across()
        .also(t!("also-text-size"))
        .ai(Ai::Change),
        choice(
            Windows("look.motion"),
            t!("motion"),
            [("full", t!("motion-full")), ("reduced", t!("motion-reduced"))],
        )
        .across()
        .also(t!("also-motion"))
        .ai(Ai::Change),
    ]
}

/// An hour of the theme by the time of day, `HH:MM`.
#[derive(Clone, Debug, PartialEq)]
enum HourCommand {
    Set(Key, String),
}

impl Commands for HourCommand {
    fn id(&self) -> &'static str {
        "theme.hour"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        let HourCommand::Set(key, _) = self;
        Some(if *key == LIGHT_FROM { t!("light-from") } else { t!("dark-from") })
    }
}

impl SetsValue<String> for HourCommand {
    fn with_value(self, value: String) -> HourCommand {
        let HourCommand::Set(key, _) = self;
        HourCommand::Set(key, value)
    }
}

/// When the light theme begins and when the dark one does.
struct Hours {
    store: Shared<Store>,
}

impl Hours {
    fn new(store: Shared<Store>) -> Hours {
        Hours { store }
    }

    /// The hour of `key`, or `built` where no file says one.
    fn time(&self, key: Key, built: &str) -> String {
        let value = self.store.get().value(key);
        let set = value.as_str().filter(|word| word.parse::<Time>().is_ok());
        set.unwrap_or(built).to_owned()
    }

    /// A box for `key`, which holds `now`, of the half hours of a day but
    /// `other`: with one time in both boxes the theme is always dark.
    fn hour(key: Key, now: String, other: &str) -> Element<HourCommand> {
        let of = half_hours(&now, other);
        let name = HourCommand::Set(key, String::new()).message();
        let combo = dukui::choice(now, move |value: String| HourCommand::Set(key, value))
            .of(of)
            .label(|word: &String| {
                word.parse::<Time>().map_or_else(|_| Text::data(word), dukui::format::time)
            })
            .combo()
            .accessible_name(name.clone().unwrap_or_else(|| t!("theme")))
            .width(Length::Fixed(240.0));
        let label = name.map_or_else(Element::empty, |name| text(name).into_element());
        row![label.width(Length::Fixed(190.0)), combo].spacing(12.0).align(Align::Center)
    }
}

impl Component for Hours {
    type Command = HourCommand;

    fn view(&self) -> Element<HourCommand> {
        let light = self.time(LIGHT_FROM, MORNING);
        let dark = self.time(DARK_FROM, EVENING);
        col![Self::hour(LIGHT_FROM, light.clone(), &dark), Self::hour(DARK_FROM, dark, &light),]
            .spacing(10.0)
    }

    fn command_state(&self, command: &HourCommand) -> CommandState {
        let HourCommand::Set(key, _) = command;
        if self.store.get().is_fixed(*key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: HourCommand, cx: &mut Cx<Hours>) {
        let HourCommand::Set(key, value) = command;
        let label = HourCommand::Set(key, String::new()).message();
        let set = StoreCommand::Set(Changes {
            key,
            label: label.unwrap_or_else(|| t!("theme")),
            dimmed: None,
            value: json!(value),
            percent: false,
            mirror: None,
        });
        cx.send(&self.store, set);
    }
}
