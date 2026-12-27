// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The home page: the journey with its 24 levels in four places, or the
//! person's own walls ([`walls_page`]), the ball's speed, the best scores,
//! and the one button that starts.
//!
//! Everything stands on the scene, a night that goes on to the window's
//! edges, in a light window too. In a window with room the page stands still
//! and the levels scroll; in a small one the plates stand one under the other
//! and the page scrolls.

use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::{Border, ControlSize, Scheme};
use dukui::{BRAND_FAMILY, Choices, Numerals, Weight};

use super::book::Kept;
use super::window::{AppCommand, Rubble};
use super::{scenes, walls_page, words};
use crate::levels;
use crate::preferences::{Mode, PreferencesCommand};
use crate::walls::Place;

/// The widest the page's plates are together, and the lists beside them.
const WIDEST: f64 = 1080.0;
/// The room at its sides.
const MARGIN: f64 = 20.0;
/// The lists have the speeds side by side, which needs all of it.
const LISTS: f64 = 250.0;
const GAP: f64 = 12.0;
/// The room at both sides of a plate's content, and that of a scroll bar.
const INSIDE: f64 = 24.0;
const SCROLL: f64 = 12.0;
/// The smallest page that stands still, with the lists beside the levels.
const BESIDE: f64 = 700.0;
const STILL: f64 = 460.0;
/// How high the title is with the room under it.
const TITLE: f64 = 86.0;
/// The least width of a level's card, its picture's height to its width,
/// and the room between two.
const CARD: f64 = 90.0;
const PICTURE: f64 = 0.58;
const CARD_GAP: f64 = 6.0;
/// The room of a best score's rank.
const RANK: f64 = 20.0;
/// The best scores that show.
const SHOWN: usize = 3;

/// The page of `window`.
pub(super) fn page(_: &Rubble) -> Element<AppCommand> {
    let page = responsive(|window: &Rubble, room: Room| {
        if room.width() >= BESIDE && room.height() >= STILL {
            still(window, room)
        } else {
            scrolling(window, room)
        }
    });
    stack![scenes::behind(), page].scheme(Scheme::Dark)
}

/// The page that stands still: the choices scroll in their plate.
fn still(window: &Rubble, room: Room) -> Element<AppCommand> {
    let margin = ((room.width() - WIDEST) / 2.0).max(MARGIN);
    let width = room.width() - 2.0 * margin - LISTS - GAP;
    let choices = row![
        ways(window, true, width).height(Length::Fill).width(Length::Fill),
        lists(window).width(Length::Fixed(LISTS)),
    ]
    .spacing(GAP)
    .align(Align::Start)
    .height(Length::Fill);
    col![title(), choices, buttons(window).padding(Inset::of(0.0, 0.0).top(12.0).bottom(14.0))]
        .spacing(0.0)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Inset::of(0.0, margin).top(26.0))
}

/// The page of a small window, with the button right under the title.
fn scrolling(window: &Rubble, room: Room) -> Element<AppCommand> {
    let round = 14.0;
    let width = room.width() - 2.0 * round;
    let content = col![title(), buttons(window), ways(window, false, width), lists(window)];
    let content = content.spacing(GAP).width(Length::Fixed(width));
    scroll(content).around(Inset::of(round, round)).align(Align::Center).id("home")
}

fn title() -> Element<AppCommand> {
    col![text(t!("app-name")).large_title(), text(t!("motto")).style(TextStyle::body().size(13.5)),]
        .spacing(0.0)
        .min_height(TITLE)
}

/// What is played, and what there is of it, in a plate of this `width`. It
/// scrolls by itself where the page stands still.
fn ways(window: &Rubble, is_still: bool, width: f64) -> Element<AppCommand> {
    let mode = window.preferences.get().mode;
    let about = match mode {
        Mode::Journey => t!("level-of", level = window.level(), of = levels::COUNT),
        Mode::Walls => t!("walls-count", count = window.shelf.get().sorted().len()),
    };
    let kinds = choice(mode, PreferencesCommand::Mode).segmented();
    let about = row![
        text(about).style(TextStyle::body().size(12.0)).color(Token::Muted),
        (mode == Mode::Walls).then(|| button(AppCommand::NewWall)),
    ]
    .spacing(8.0)
    .align(Align::Center);
    let head = if is_still {
        row![kinds, spacer(), about].align(Align::Center)
    } else {
        col![kinds, about].spacing(8.0)
    };
    let content = match mode {
        Mode::Journey if is_still => {
            let journey = journey(window, width - INSIDE - SCROLL);
            scroll(journey).id("levels").height(Length::Fill).into_element()
        }
        Mode::Journey => journey(window, width - INSIDE),
        Mode::Walls => walls_page::walls(window, is_still),
    };
    let content = col![head, content].spacing(12.0);
    let content = if is_still { content.height(Length::Fill) } else { content };
    card(content.width(Length::Fill)).over_scene().width(Length::Fill)
}

/// The four places with their levels, whose cards fill the `width`.
fn journey(window: &Rubble, width: f64) -> Element<AppCommand> {
    let across = ((width + CARD_GAP) / (CARD + CARD_GAP)).floor();
    let across = across.clamp(1.0, f64::from(levels::OF_A_PLACE));
    let card = ((width + CARD_GAP) / across - CARD_GAP).floor();
    let places = Place::ALL.into_iter().zip(0..).map(|(place, at)| {
        let first = at * levels::OF_A_PLACE + 1;
        let title = TextStyle::body().font(BRAND_FAMILY).size(13.5).weight(Weight::Semibold);
        let heading = row![
            text(place.label()).style(title).into_element().heading_level(2),
            text(words::place_about(place)).style(TextStyle::body().size(12.0)).color(Token::Muted),
        ]
        .spacing(8.0)
        .align(Align::Baseline);
        col![heading, levels_from(window, first, card)].spacing(6.0).id(("place", at)).key(at)
    });
    col(places).spacing(12.0)
}

/// The cards of one place's levels, of this `width` each.
fn levels_from(window: &Rubble, first: u8, width: f64) -> Element<AppCommand> {
    let (chosen, reached) = (window.level(), window.book.get().results.reached);
    choice(chosen, AppCommand::Level)
        .of(first..first + levels::OF_A_PLACE)
        .label(|&level| t!("level-named", level = level, name = words::level_name(level)))
        .drawn(move |&level| level_card(level, width, level == chosen, level <= reached))
        .describe(move |&level| if level <= reached { t!("reached") } else { t!("not-reached") })
        .spacing(CARD_GAP)
}

fn level_card(level: u8, width: f64, is_chosen: bool, is_reached: bool) -> Element<AppCommand> {
    let name = if is_reached { words::level_name(level) } else { t!("not-reached") };
    // As the longest number stands before "Not reached".
    let style = TextStyle::body().size(if is_reached { 11.0 } else { 10.0 });
    let words = row![
        text(format::number(u32::from(level)))
            .style(style.clone().weight(Weight::Semibold))
            .single_line()
            .shrink_priority(1),
        text(name).style(style).single_line(),
    ]
    .spacing(if is_reached { 4.0 } else { 2.0 });
    let card = card(words)
        .picture(scenes::level(level).height(Length::Fixed((width * PICTURE).round())))
        .width(Length::Fixed(width));
    let card = if is_chosen { card.border(Border::Chosen) } else { card };
    if !is_reached {
        return card.opacity(0.57);
    }
    // A choice hears one press; the second of two plays the level.
    let twice = canvas(|_, _| ()).on_gesture(double_tap_at(move |_| AppCommand::PlayLevel(level)));
    let twice = twice.describe(words::level_name(level));
    card.overlay(Some(twice.width(Length::Fill).height(Length::Fill)), Anchor::Center)
}

/// What starts, and what waits.
fn buttons(window: &Rubble) -> Element<AppCommand> {
    let book = window.book.get();
    let first = match book.under_way() {
        Some(kept) => going_on(kept),
        None => match window.preferences.get().mode {
            Mode::Journey => {
                let words = t!("play-level", level = window.level());
                start(AppCommand::NewGame(None), words)
            }
            Mode::Walls if window.chosen_wall().is_some() => {
                start(AppCommand::NewGame(None), t!("play-this-wall"))
            }
            Mode::Walls => start(AppCommand::NewWall, t!("rubble-new-wall")),
        },
    };
    let first = first.initial_focus().id("onward");
    let has_game = book.under_way().is_some();
    let about = match (has_game, book.was_closed) {
        (true, true) => t!("was-closed"),
        (true, false) => t!("waits-here"),
        (false, _) if window.preferences.get().mode == Mode::Walls => t!("three-lives"),
        (false, _) => t!("three-lives-journey"),
    };
    let other = has_game || window.preferences.get().mode == Mode::Walls;
    let other = if other {
        has_game.then(|| button(AppCommand::NewGame(None)).control_size(ControlSize::Scene))
    } else {
        Some(button(AppCommand::FromTheStart).control_size(ControlSize::Scene))
    };
    let about = text(about).style(TextStyle::body().size(12.5));
    wrap![first, other, about].spacing(10.0).align(Align::Center)
}

/// The button that goes on with the game under way, and says where.
fn going_on(kept: &Kept) -> Element<AppCommand> {
    let seen = kept.game.seen();
    let words = match seen.level {
        Some(level) => t!("go-on-in", level = level, points = seen.score),
        None => t!("go-on-with", name = Text::data(&seen.name), points = seen.score),
    };
    start(AppCommand::GoOn, words)
}

/// The one button that stands out, which begins or goes on.
fn start(command: AppCommand, words: Text) -> Element<AppCommand> {
    let style = TextStyle::body().size(14.0).weight(Weight::Semibold);
    button(command).content(text(words).style(style)).prominent().control_size(ControlSize::Scene)
}

/// The speed, the best scores at it, and what the chosen level or wall
/// brought.
fn lists(window: &Rubble) -> Element<AppCommand> {
    let speed = window.preferences.get().speed;
    let speed = plate(col![
        heading(t!("preferences-speed")),
        choice(speed, PreferencesCommand::Speed).segmented(),
        heading(t!("best-at", speed = speed.label())),
        best(window),
    ]);
    col![speed, chosen(window)].spacing(GAP)
}

fn plate(content: Element<AppCommand>) -> Element<AppCommand> {
    card(content.spacing(7.0).width(Length::Fill)).over_scene().width(Length::Fill)
}

fn heading(title: Text) -> Element<AppCommand> {
    let style = TextStyle::body().size(12.0).weight(Weight::Semibold);
    text(title).style(style).into_element().heading_level(2)
}

/// The best games of the journey at the chosen speed.
fn best(window: &Rubble) -> Element<AppCommand> {
    let book = window.book.get();
    let speed = window.preferences.get().speed;
    let mut rows: Vec<(Text, u32)> = book
        .results
        .journey_at(speed)
        .map(|best| (format::month_day(best.day), best.points))
        .collect();
    let earlier = book.results.earlier.iter().filter(|earlier| earlier.speed == speed);
    rows.truncate(SHOWN);
    let ranked = rows.len();
    rows.extend(earlier.map(|earlier| (t!("earlier"), earlier.points)));
    if rows.is_empty() {
        return muted(t!("no-games-yet"));
    }
    let row = |(at, (label, points)): (usize, (Text, u32))| {
        let points = text(format::number(points));
        let style = TextStyle::body().size(12.5).numerals(Numerals::Tabular);
        row![
            col![(at < ranked).then(|| rank(at + 1))].width(Length::Fixed(RANK)),
            text(label).style(TextStyle::body().size(12.5)),
            spacer(),
            points.style(style.weight(Weight::Semibold)),
        ]
        .read_as_one()
        .key(at)
    };
    col(rows.into_iter().enumerate().map(row)).spacing(3.0)
}

fn rank(at: usize) -> Element<AppCommand> {
    let style = TextStyle::body().size(12.5).numerals(Numerals::Tabular);
    text(format::number(at)).style(style).color(Token::Muted).into_element()
}

fn muted(words: Text) -> Element<AppCommand> {
    text(words).style(TextStyle::body().size(12.5)).color(Token::Muted).into_element()
}

/// What the chosen level or wall brought.
fn chosen(window: &Rubble) -> Option<Element<AppCommand>> {
    let book = window.book.get();
    let (title, points, about) = match window.preferences.get().mode {
        Mode::Journey => {
            let level = window.level();
            let best = book.results.level(level)?;
            let fall = (best.fall > 0).then(|| t!("bricks-in-one-fall", bricks = best.fall));
            (t!("best-on-level", level = level), best.points, fall)
        }
        Mode::Walls => {
            let id = window.chosen_wall()?;
            let points = book.results.wall(&id).map_or(0, |wall| wall.points);
            (t!("best-on-wall"), points, None)
        }
    };
    let number = if points > 0 { format::number(points) } else { t!("none") };
    let style = TextStyle::body().font(BRAND_FAMILY).size(20.0).weight(Weight::Semibold);
    let number = text(number).style(style.numerals(Numerals::Tabular));
    Some(plate(col![heading(title), number, about.map(muted)]))
}
