// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the pages share: what a game is called and how long it took.

use dukui::Choices;
use dukui::format::DurationStyle;
use dukui::prelude::*;

use crate::preferences::Deals;
use crate::rules::{Choice, Draw, Kind, Passes, SpiderSuits};

/// A text as a client and the clipboard get it.
pub(crate) fn said(text: &Text) -> String {
    format::in_words(text)
}

/// What the strip calls a game: "Spider · two suits".
pub(crate) fn choice(choice: Choice) -> Text {
    let name = choice.kind().label();
    match choice {
        Choice::Klondike { draw: Draw::Three, .. } => t!("choice-klondike-three", game = name),
        Choice::Spider { suits } => match suits {
            SpiderSuits::One => t!("choice-spider-one", game = name),
            SpiderSuits::Two => t!("choice-spider-two", game = name),
            SpiderSuits::Four => t!("choice-spider-four", game = name),
        },
        _ => name,
    }
}

/// The choices alone, for a row of the statistics: "Draw one, can be won".
pub(crate) fn choices(choice: Choice) -> Text {
    match choice {
        Choice::Klondike { draw, winnable, points } => {
            let drawn = match draw {
                Draw::One => t!("row-draw-one"),
                Draw::Three => t!("row-draw-three"),
            };
            let deals = if winnable { Deals::Winnable } else { Deals::Any };
            let deals = match deals {
                Deals::Winnable => t!("row-winnable"),
                Deals::Any => t!("row-any"),
            };
            if points {
                t!("row-klondike", draw = drawn, deals = deals)
            } else {
                t!("row-klondike-pointless", draw = drawn, deals = deals)
            }
        }
        Choice::Spider { suits: SpiderSuits::One } => t!("row-suits-one"),
        Choice::Spider { suits: SpiderSuits::Two } => t!("row-suits-two"),
        Choice::Spider { suits: SpiderSuits::Four } => t!("row-suits-four"),
        Choice::FreeCell { cells } => t!("row-cells", cells = cells.label()),
        Choice::TriPeaks { wrap: true } => t!("row-joins-up"),
        Choice::TriPeaks { wrap: false } => t!("row-ends"),
        Choice::Pyramid { passes: Passes::One } => t!("row-passes-one"),
        Choice::Pyramid { passes: Passes::Three } => t!("row-passes-three"),
        Choice::Pyramid { passes: Passes::Unlimited } => t!("row-passes-any"),
    }
}

/// The solitaire with all its choices, for a client.
pub(crate) fn whole_choice(choice: Choice) -> Text {
    t!("whole-choice", game = choice.kind().label(), choices = choices(choice))
}

/// What a solitaire is about, in a sentence.
pub(crate) fn about(kind: Kind) -> Text {
    match kind {
        Kind::Klondike => t!("about-klondike"),
        Kind::Spider => t!("about-spider"),
        Kind::FreeCell => t!("about-free-cell"),
        Kind::TriPeaks => t!("about-tri-peaks"),
        Kind::Pyramid => t!("about-pyramid"),
    }
}

/// A day by its name: "Friday, December 25", with the year only where it is
/// another.
pub(crate) fn day(day: Date) -> Text {
    if day.year() == system::today().year() {
        format::full_month_day(day)
    } else {
        format::date(day, DateStyle::Full)
    }
}

/// The time a game took so far, as a clock: "4:12".
pub(crate) fn clock(milliseconds: u64) -> Text {
    format::duration(Duration::from_millis(milliseconds), DurationStyle::Clock)
}
