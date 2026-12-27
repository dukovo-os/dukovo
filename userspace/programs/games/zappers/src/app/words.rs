// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the pages share: what a game and a stage are called and how
//! they stand.

use dukui::Choices;
use dukui::prelude::*;
use dukui::stored::SetAside;

use crate::kept::Results;
use crate::rules::{Boss, Choice, Power};
use crate::stages;
use crate::world::Counts;

/// A text as a client and the clipboard get it.
pub(crate) fn said(text: &Text) -> String {
    format::in_words(text)
}

/// What the lists call a game: "Stages · Normal".
pub(crate) fn choice(choice: Choice) -> Text {
    match choice {
        Choice::Stages { speed, .. } => t!("choice-stages", speed = speed.label()),
        Choice::Endless { speed } => t!("choice-endless", speed = speed.label()),
        Choice::One { stage, speed } => {
            t!("choice-one", stage = self::stage(stage), speed = speed.label())
        }
    }
}

/// The name of the stage of `number`.
pub(crate) fn name(number: u8) -> Text {
    // The stages' own test reads each of them.
    stages::stage(number)
        .map_or_else(|_| t!("stage-number", number = number), |stage| Text::data(&stage.name))
}

/// "Stage 12 · Chevron".
pub(crate) fn stage(number: u8) -> Text {
    t!("stage-named", number = number, name = name(number))
}

/// The stage of `round`, which is said from the second on.
pub(crate) fn stage_in(number: u8, round: u32) -> Text {
    if round > 1 {
        t!("stage-round", round = round, number = number, name = name(number))
    } else {
        stage(number)
    }
}

/// The same beside the word "Stage": "12 · Chevron".
pub(crate) fn stage_short(number: u8, round: u32) -> Text {
    if round > 1 {
        t!("stage-short-round", round = round, number = number, name = name(number))
    } else {
        t!("stage-short", number = number, name = name(number))
    }
}

/// How the figure of `stage` stands in the sky, as the reader says it after
/// the stage's name.
pub(crate) fn figure_state(stage: u8, results: &Results) -> Text {
    match results.figure(stage) {
        Some(figure) if figure.gold => t!("figure-gold"),
        Some(_) => t!("figure-joined"),
        None if stage <= results.reached => t!("figure-reached"),
        None => t!("figure-not-reached"),
    }
}

/// What is said of a figure that is chosen: how it stands, and its best.
pub(crate) fn figure_about(stage: u8, results: &Results) -> Text {
    let state = figure_state(stage, results);
    match results.figure(stage).map_or(0, |figure| figure.best) {
        0 => state,
        best => t!("figure-best", state = state, points = best),
    }
}

/// The boss of `stage`, if it has one, and how it is beaten.
pub(crate) fn boss_of(stage: u8) -> Option<Boss> {
    stages::stage(stage).ok()?.boss
}

pub(crate) fn boss_about(boss: Boss) -> Text {
    match boss {
        Boss::Lantern => t!("boss-lantern"),
        Boss::Loom => t!("boss-loom"),
        Boss::Orrery => t!("boss-orrery"),
        Boss::Zenith => t!("boss-zenith"),
    }
}

pub(crate) fn power(power: Power) -> Text {
    match power {
        Power::Twin => t!("power-twin"),
        Power::Fan => t!("power-fan"),
        Power::Rapid => t!("power-rapid"),
        Power::Shield => t!("power-shield"),
        Power::Life => t!("power-life"),
    }
}

/// What the reader says the field is: the stage and how the game stands.
pub(crate) fn field(counts: &Counts) -> Text {
    let stage = stage_in(counts.stage, counts.round);
    match &counts.boss {
        Some(fight) => {
            let left = fight.parts.iter().filter(|part| part.0 > 0).count();
            t!("field-boss", stage = stage, ships = counts.ships, parts = left)
        }
        None => {
            let left = counts.lit.iter().filter(|lit| !**lit).count();
            t!("field-drones", stage = stage, ships = counts.ships, drones = left)
        }
    }
}

/// The line a cleared stage gets: its figure joins the sky.
pub(crate) fn joins(stage: u8, gold: bool) -> Text {
    if gold { t!("joins-in-gold", name = name(stage)) } else { t!("joins", name = name(stage)) }
}

/// What is said once of a damaged file: what it held, and what became of it.
pub(crate) fn aside(aside: &SetAside) -> [Text; 2] {
    let what = if aside.holds::<Results>() { t!("aside-results") } else { t!("aside-game") };
    let file = Text::data(&aside.name);
    let about = if aside.yesterday {
        t!("aside-yesterday", file = file)
    } else {
        t!("aside-file", file = file)
    };
    [what, about]
}

/// The time all games took together: "3:12 h", or "12 min".
pub(crate) fn long_time(milliseconds: u64) -> Text {
    let minutes = milliseconds / 60_000;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let shown = if hours == 0 { minutes.to_string() } else { format!("{minutes:02}") };
    t!("long-time", hours = hours, minutes = Text::data(&shown))
}

/// The time a game took: "8 min 12 s".
pub(crate) fn time(milliseconds: u64) -> Text {
    let seconds = milliseconds / 1000;
    t!("time-taken", minutes = seconds / 60, seconds = seconds % 60)
}
