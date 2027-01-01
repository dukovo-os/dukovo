// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip over the table: what counts at the start, the game's name in
//! the middle, Undo, Hint, New deal and the Game menu at the end. It stands
//! on the window's own glass.
//!
//! In a narrower window the parts leave one after the other: the name
//! first, then New deal, the time, and Hint, which are in the Game menu too.
//! The first count, Undo and the menu stay.

use dukui::icon;
use dukui::layout::Room;
use dukui::menu;
use dukui::prelude::*;
use dukui::style::{Border, Corner};
use dukui::{BRAND_FAMILY, Button, Weight};

use super::played::{Played, Stands};
use super::window::{AppCommand, Suits};
use super::words;
use crate::rules::{Choice, Kind, Move, Pile};

/// How high the strip is.
const HIGH: f64 = 42.0;

/// The narrowest strips that have the name, the button for a new deal and
/// the keys, the third count, and the second button.
const NAMED: f64 = 800.0;
const WITH_NEW: f64 = 660.0;
const WITH_THREE: f64 = 520.0;
const WITH_SECOND: f64 = 420.0;
/// The narrowest strip that has the words of the mark of a game played with
/// help, what the mark takes of the strip, and what its star alone does.
const WITH_WORDS: f64 = 660.0;
const HELPED: f64 = 150.0;
const HELPED_ALONE: f64 = 45.0;

/// The strip of the game on the table.
pub(super) fn strip() -> Element<AppCommand> {
    responsive(|window: &Suits, room: Room| match &window.played {
        Some(played) => versions(window, played, room.width()),
        None => Element::empty(),
    })
    .height(Length::Fixed(HIGH))
    .extend_glass()
}

/// The strip as it is in a `width` that English words have room in, and after
/// it as it is in each narrower one, for longer words and larger ones.
fn versions(window: &Suits, played: &Played, width: f64) -> Element<AppCommand> {
    // What the strip says for a while wraps in the room that there is.
    if window.note.is_some() {
        return of(window, played, width);
    }
    let narrower = [NAMED, WITH_NEW, WITH_THREE, WITH_SECOND];
    let narrower = narrower.into_iter().map(|least| least - 1.0).filter(|less| *less < width);
    first_fit(std::iter::once(width).chain(narrower).map(|width| of(window, played, width)))
}

fn of(window: &Suits, played: &Played, width: f64) -> Element<AppCommand> {
    // What the strip says for a while needs the mark's room too.
    let is_helped =
        played.game.history.helped() && (window.note.is_none() || width >= NAMED + HELPED);
    // The mark of a game played with help takes the room of what may leave.
    let marked = if width >= WITH_WORDS { HELPED } else { HELPED_ALONE };
    let width = if is_helped { width - marked } else { width };
    let name = window.note.clone().unwrap_or_else(|| words::choice(played.seen.choice));
    let named = width >= NAMED || window.note.is_some();
    // What the strip says for a while needs the room of the counts.
    let values = match width {
        _ if window.note.is_some() && width < NAMED => usize::from(width >= WITH_THREE),
        _ if width >= WITH_THREE => 3,
        _ if width >= WITH_SECOND => 2,
        _ => 1,
    };
    let said = window.note.is_some() && width < NAMED;
    let counts = counts(played).into_iter().take(values);
    let with_key = width >= WITH_NEW;
    let undo = keyed(AppCommand::Undo, t!("suits-undo"), t!("key-undo"), with_key);
    let lost = played.stands != Stands::Open || played.way_back;
    let second = if lost {
        let back = keyed(AppCommand::WayBack, t!("suits-way-back"), t!("key-way-back"), with_key);
        if played.way_back || played.says_lost() { back.primary() } else { back }
    } else {
        keyed(AppCommand::Hint, t!("suits-hint"), t!("key-hint"), with_key)
    };
    let name_style = if window.note.is_some() {
        TextStyle::body().size(12.5)
    } else {
        TextStyle::body().font(BRAND_FAMILY).size(15.0).weight(Weight::Semibold)
    };
    row![
        row(counts.enumerate().map(|(at, (label, value))| figure(label, value).key(at)))
            .spacing(18.0),
        spacer(),
        named.then(|| text(name).style(name_style).max_lines(2)),
        named.then(spacer),
        is_helped.then(|| helped(marked == HELPED)),
        (!said).then_some(undo),
        (width >= WITH_SECOND && !said).then_some(second),
        (width >= WITH_NEW && !lost).then(|| button(AppCommand::NewGame(None))),
        menu_button(t!("game-menu"), Suits::game_menu),
    ]
    .spacing(8.0)
    .align(Align::Center)
    .padding(Inset::default().start(12.0).end(10.0).bottom(2.0))
}

/// The mark of a game that was played with help: the star alone where there
/// is no room for the words.
fn helped(with_words: bool) -> Element<AppCommand> {
    let content = if with_words {
        let words = text(t!("with-help")).style(TextStyle::body().size(12.0)).single_line();
        row![icon::decorative("starred"), words]
    } else {
        row![icon::icon("starred", t!("with-help"))]
    };
    content
        .spacing(5.0)
        .align(Align::Center)
        .padding(Inset::vertical(2.0).horizontal(9.0))
        .clip(Outline::Rounded(Corner::Balloon))
        .border(Border::Normal)
        .tooltip(t!("helped-about"))
}

/// A button that says its key beside its name where there is room.
fn keyed(
    command: AppCommand,
    name: Text,
    key: Text,
    with_key: bool,
) -> Button<AppCommand, AppCommand> {
    let button = button(command);
    if !with_key {
        return button;
    }
    let key = text(key).style(TextStyle::body().size(11.0)).color(Token::Muted);
    button.content(row![text(name), key].spacing(6.0).align(Align::Baseline))
}

/// What counts in the game, what matters most first.
fn counts(played: &Played) -> Vec<(Text, Text)> {
    let seen = &played.seen;
    let number = |number: u32| format::number(number);
    let moves = (t!("moves"), number(played.game.history.at() as u32));
    let time = (t!("time"), words::clock(played.game.played_ms));
    match seen.choice {
        Choice::Klondike { .. } => {
            let score = seen.points.map(|points| (t!("score"), number(points)));
            score.into_iter().chain([moves, time]).collect()
        }
        Choice::Spider { .. } => {
            vec![(t!("runs"), t!("some-of", count = seen.runs, of = 8)), moves, time]
        }
        Choice::FreeCell { .. } => {
            let deal = played.game.history.deal().number;
            vec![(t!("deal"), format::number(deal)), moves, time]
        }
        Choice::TriPeaks { .. } => {
            vec![(t!("left"), number(seen.left.into())), (t!("run"), number(seen.run.into())), time]
        }
        Choice::Pyramid { .. } => {
            let pairs = (t!("pairs"), number(pairs(played)));
            let passes = seen.passes_left.map(|left| (t!("passes-left"), number(left)));
            std::iter::once(pairs).chain(passes).chain([time]).collect()
        }
    }
}

/// The pairs that were taken off the pyramid, a king for a pair of his own.
fn pairs(played: &Played) -> u32 {
    let history = &played.game.history;
    let away =
        |mv: &&Move| matches!(mv, Move::Pair { .. } | Move::Carry { to: Pile::Foundation(_), .. });
    debug_assert_eq!(played.seen.choice.kind(), Kind::Pyramid);
    history.moves().iter().take(history.at()).filter(away).count() as u32
}

impl Suits {
    /// The Game menu: everything that can be done at the table.
    pub(super) fn game_menu(&self) -> Menu<AppCommand> {
        menu![
            t!("game-menu"),
            menu::item(AppCommand::NewGame(None)),
            menu::item(AppCommand::PlayToday),
            menu::item(AppCommand::StartAgain),
            menu::separator(),
            menu::item(AppCommand::Undo),
            menu::item(AppCommand::Redo),
            menu::item(AppCommand::Hint),
            menu::item(AppCommand::WayBack),
            menu::item(AppCommand::Finish),
            menu::separator(),
            menu::item(AppCommand::ShowDays),
            menu::item(AppCommand::ShowStatistics),
            menu::separator(),
            menu::item(Standard::FullScreen),
            menu::item(Standard::Preferences),
            menu::item(AppCommand::HowToPlay),
            menu::separator(),
            menu::item(AppCommand::GoHome),
        ]
    }
}
