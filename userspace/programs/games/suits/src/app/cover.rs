// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table's page: the strip, the table, and what lies over it.
//!
//! A game that can't be won says so on a plate at the bottom, with the last
//! moment to win from and the line of the whole game: the way back. A game
//! that is won shades the table and says what it brought, with one
//! prominent button that Enter presses too.

mod line;

use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::ControlSize;
use dukui::{BRAND_FAMILY, Weight};

use super::book::Notice;
use super::played::{Played, Stands};
use super::strip::strip;
use super::window::{AppCommand, Suits};
use super::words;
use crate::rules::Move;
use crate::say;
use crate::solver::Winnable;

/// How wide the plate of a won game is.
const PLATE: f64 = 430.0;
/// The narrowest table on which the buttons of the way back stand beside
/// its words.
const BESIDE: f64 = 620.0;

/// The page of the game on the table.
pub(super) fn table(window: &Suits) -> Element<AppCommand> {
    debug_assert!(window.played.is_some());
    let table = responsive(|window: &Suits, room: Room| {
        let Some(played) = &window.played else { return Element::empty() };
        let is_open = played.way_back || (played.says_lost() && played.is_on());
        super::table::table(window, played, room.size())
            .overlay(is_open.then(|| way_back(played, room.width())), Anchor::Bottom)
            .overlay(played.says_won().then(|| won(window, played)), Anchor::Center)
    });
    col![strip(), table.height(Length::Fill)].spacing(0.0)
}

/// The plate at the bottom: whether the game can still be won, and the line
/// of all its moments.
fn way_back(played: &Played, width: f64) -> Element<AppCommand> {
    let history = &played.game.history;
    let is_lost = played.says_lost();
    let (title, about) = match played.stands {
        _ if !is_lost => (t!("way-back"), t!("way-back-about")),
        Stands::Lost(Some(found)) => (t!("lost"), last_chance(played, found)),
        Stands::Lost(None) => (t!("lost"), t!("last-chance-none")),
        Stands::Open | Stands::Looking => (t!("lost"), t!("lost-looking")),
    };
    let about = text(about).style(TextStyle::body().size(12.5)).color(Token::Muted);
    let name = TextStyle::display().font(BRAND_FAMILY).size(14.5).weight(Weight::Semibold);
    let said = col![text(title.clone()).style(name), about].spacing(3.0);
    let there = match played.stands {
        Stands::Lost(Some(found)) if is_lost => Some(found.moment as u32),
        _ => None,
    };
    let buttons = row![
        there.map(|moment| {
            button(AppCommand::GoBackThere { moment }).prominent().control_size(ControlSize::Scene)
        }),
        is_lost.then(|| button(AppCommand::PlayOn).control_size(ControlSize::Scene)),
        (!is_lost).then(|| button(AppCommand::WayBack).content(text(t!("way-back-close")))),
    ]
    .spacing(10.0);
    let head = if width >= BESIDE {
        row![said.width(Length::Fill), buttons].spacing(14.0).align(Align::Center)
    } else {
        col![said, buttons].spacing(10.0)
    };
    let of = history.moves().len();
    let marked = match played.stands {
        Stands::Lost(Some(found)) => Some(found.moment),
        _ => None,
    };
    let line = line::line(history.at(), of, marked);
    let small = |words: Text| {
        text(words).style(TextStyle::body().size(11.5)).color(Token::Muted).single_line()
    };
    let line = row![small(t!("dealt")), line.width(Length::Fill), small(t!("move-at", moves = of))]
        .spacing(10.0)
        .align(Align::Center);
    // A plate's own padding is 12 all round.
    let content = col![head, line].spacing(10.0).padding(Inset::vertical(1.0).horizontal(8.0));
    card(content).over_scene().width(Length::Fixed(width)).accessible_name(title)
}

/// What the plate says of the last moment to win from.
fn last_chance(played: &Played, found: Winnable) -> Text {
    let history = &played.game.history;
    let moment = found.moment as u32;
    if !found.sure {
        return t!("last-chance-unsure", moves = moment);
    }
    let seen = history.table_at(found.moment).seen();
    let card = match history.moves().get(found.moment) {
        Some(&Move::Carry { from, count, .. }) => say::first_of(&seen, from, count),
        Some(&Move::Pair { a, .. }) => say::first_of(&seen, a, 1),
        Some(Move::Stock) | None => None,
    };
    match card {
        Some(card) => t!("last-chance", moves = moment, card = say::card_within(card)),
        None => t!("last-chance-stock", moves = moment),
    }
}

/// What a won game brought, and what comes next.
fn won(window: &Suits, played: &Played) -> Element<AppCommand> {
    let recorded = window.book.get().recorded;
    let helped = played.game.history.helped();
    let title = match () {
        () if helped => t!("won"),
        () if recorded.is_fastest && recorded.fastest_ms.is_some() => t!("won-fastest"),
        () if recorded.is_shortest && recorded.fewest.is_some() => t!("won-shortest"),
        () => t!("won"),
    };
    let about = match played.game.day {
        Some(day) => t!("won-day", day = format::long_month_day(day)),
        None => words::whole_choice(played.seen.choice),
    };
    let results = col![
        helped.then(|| text(t!("helped-about")).color(Token::Muted)),
        facts(results(played, &recorded)).at_ends(),
    ];
    let plate = plate(title)
        .description(about)
        .content(results.spacing(13.0))
        .button(button(AppCommand::NewGame(None)).prominent())
        .button(button(AppCommand::GoHome))
        .button(button(AppCommand::ShowStatistics))
        .max_width(PLATE);
    cover(plate).into_element()
}

/// The rows of what a game brought: its numbers, and the best before it.
fn results(played: &Played, before: &crate::kept::Recorded) -> Vec<(Text, Element<AppCommand>)> {
    let number = |number: u32| format::number(number);
    let mut rows = vec![(t!("time"), value(words::clock(played.game.played_ms), 20.0))];
    if let Some(fastest) = before.fastest_ms {
        rows.push((t!("fastest-before"), value(words::clock(fastest), 13.0)));
    }
    rows.push((t!("moves"), value(number(played.game.history.at() as u32), 13.0)));
    if let Some(fewest) = before.fewest {
        rows.push((t!("fewest-before"), value(number(fewest), 13.0)));
    }
    if let Some(points) = played.seen.points {
        rows.push((t!("score"), value(number(points), 13.0)));
    }
    rows
}

fn value(words: Text, size: f32) -> Element<AppCommand> {
    let style = TextStyle::body().size(size).weight(Weight::Semibold);
    text(words).style(style.numerals(dukui::Numerals::Tabular)).into_element()
}

/// What the person is told once of the files, over the bottom of a page.
pub(super) fn told(notice: &Notice) -> Element<AppCommand> {
    let (what, about) = match notice {
        Notice::Aside(aside) => {
            let [what, about] = say::aside(aside);
            (what, about)
        }
        Notice::NotKept(why) => (t!("not-kept"), t!("not-kept-about", why = why.reason())),
        Notice::Elsewhere => (t!("not-kept"), t!("elsewhere-about")),
    };
    let good = button(AppCommand::Understood).content(text(t!("go-on-after"))).primary();
    plate(what).description(about).button(good).into_element()
}

/// What the page says while a deal that can be won is looked for.
pub(super) fn looking() -> Element<AppCommand> {
    plate(t!("looking")).description(t!("looking-about")).into_element()
}
