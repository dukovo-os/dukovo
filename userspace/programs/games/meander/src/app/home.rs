// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The home page: the ways to play, their choices, today's garden and the
//! best ones, and the one button that starts.
//!
//! Everything stands on the garden that goes on to the window's edges. In a
//! narrow window the plates stand one under the other and the page scrolls.

use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::{Border, ControlSize};
use dukui::{Choices, Numerals, Weight};

use super::window::{AppCommand, Meander};
use super::{scenes, words};
use crate::kept::{Best, Day};
use crate::preferences::{Mode, PreferencesCommand};
use crate::rules::{Choice, Speed};

/// The widest the page's plates are together.
const WIDEST: f64 = 864.0;
/// The width of a way's card, and its least in a pair; the gap between two,
/// and how high the picture is; the width of the best lists beside the
/// choices, and the gap between them.
const WAY: f64 = 196.0;
const LEAST_WAY: f64 = 140.0;
const WAYS_GAP: f64 = 14.0;
const WAY_HIGH: f64 = 104.0;
const LISTS: f64 = 338.0;
const GAP: f64 = 16.0;
/// The least room over a page, and how far its title may reach into the
/// hedge behind it.
const ABOVE: f64 = 22.0;
const INTO_THE_HEDGE: f64 = 3.0;
/// The narrowest page on which the lists stand beside the choices.
const BESIDE: f64 = 700.0;
/// The lowest page that has its buttons in sight under the choices. On a
/// smaller one they come first.
const STILL: f64 = 500.0;
/// The best scores that show.
const SHOWN: usize = 3;

/// The page of `window`.
pub(super) fn page(_: &Meander) -> Element<AppCommand> {
    let page = responsive(|window: &Meander, room: Room| {
        let width = (room.width() - 2.0 * round(room)).min(WIDEST);
        let is_small = width < BESIDE || room.height() < STILL;
        let content = col![
            title(),
            is_small.then(|| starts(window, Some(width)).padding(Inset::default().bottom(14.0))),
            ways(window, width).align_self(Align::Start).padding(Inset::default().bottom(14.0)),
            plates(window, width, !is_small),
        ]
        .spacing(0.0)
        .width(Length::Fixed(width));
        scroll(content).around(around(room)).align(Align::Center).id("home")
    });
    stack![scenes::behind(false), page].into_element()
}

/// The room beside a page, less in a narrow window.
pub(super) fn round(room: Room) -> f64 {
    if room.width() < 700.0 { 14.0 } else { 30.0 }
}

/// The room round a page that lies on the garden.
pub(super) fn around(room: Room) -> Inset {
    let above = (scenes::hedge(room.height()) - INTO_THE_HEDGE).max(ABOVE);
    Inset::vertical(ABOVE).top(above).horizontal(round(room))
}

fn title() -> Element<AppCommand> {
    col![text(t!("app-name")).large_title(), text(t!("motto")).style(TextStyle::body().size(13.5)),]
        .spacing(0.0)
        .min_height(88.0)
}

/// The four ways to play, each a card with a picture: side by side, or two
/// and two where `width` has no room for four.
fn ways(window: &Meander, width: f64) -> Element<AppCommand> {
    let chosen = window.preferences.get().mode;
    let reached = window.book.get().results.reached;
    let pair = ((width - WAYS_GAP) / 2.0).floor();
    let wide = if pair < LEAST_WAY { WAY } else { pair.min(WAY) };
    choice(chosen, PreferencesCommand::Mode)
        .drawn(move |&mode| {
            let card = way(mode, reached, wide);
            if mode == chosen { card.border(Border::Chosen) } else { card }
        })
        .describe(move |&mode| about(mode, reached))
        .spacing(WAYS_GAP)
}

/// What the card of `mode` says of it under its name.
fn about(mode: Mode, reached: u8) -> Text {
    match mode {
        Mode::Classic => t!("way-classic-about"),
        Mode::Mazes if reached > 1 => t!("way-mazes-about-at", maze = reached),
        Mode::Mazes => t!("way-mazes-about"),
        Mode::Today => t!("way-today-about"),
        Mode::Two => t!("way-two-about"),
    }
}

fn way(mode: Mode, reached: u8, wide: f64) -> Element<AppCommand> {
    let words = col![
        text(mode.label()).style(TextStyle::body().size(13.5).weight(Weight::Semibold)),
        text(about(mode, reached)).style(TextStyle::body().size(12.0)).color(Token::Muted),
    ]
    .spacing(1.0);
    card(words)
        .picture(scenes::way(mode).height(Length::Fixed(WAY_HIGH)))
        .over_scene()
        .width(Length::Fixed(wide))
        .height(Length::Fill)
}

/// The choices, `with_buttons` under them, and the lists beside or under
/// both.
fn plates(window: &Meander, width: f64, with_buttons: bool) -> Element<AppCommand> {
    let beside = width >= BESIDE;
    let start_width = if beside { width - LISTS - GAP } else { width };
    let start =
        col![plate(choices(window), start_width), with_buttons.then(|| starts(window, None)),]
            .spacing(14.0)
            .width(Length::Fixed(start_width));
    let lists_width = if beside { LISTS } else { width };
    let lists = [Some(today(window)), best(window)];
    let lists = lists.into_iter().flatten().enumerate();
    let lists = col(lists.map(|(at, list)| plate(list, lists_width).key(at))).spacing(9.0);
    if beside {
        row![start, lists].spacing(GAP).align(Align::Start)
    } else {
        col![start, lists].spacing(GAP)
    }
}

/// A plate as wide as `width`.
fn plate(content: Element<AppCommand>, width: f64) -> Element<AppCommand> {
    // A plate's own padding is 12 all round.
    card(content.padding(Inset::default().horizontal(2.0))).over_scene().width(Length::Fixed(width))
}

/// What the chosen way to play lets the person choose, and nothing else.
fn choices(window: &Meander) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let about = |words: Text| text(words).style(small()).color(Token::Muted);
    let speed = || choice(preferences.speed, PreferencesCommand::Speed).segmented();
    match preferences.mode {
        Mode::Classic => col![
            form![
                speed(),
                choice(preferences.edges, PreferencesCommand::Edges).segmented(),
                choice(preferences.size, PreferencesCommand::Size).segmented(),
            ]
            .spacing(13.0),
            about(best_so_far(window)),
        ],
        Mode::Mazes => {
            let maze = window.maze();
            col![
                form![choice(words::garden_of(maze), AppCommand::Place).segmented(), speed()]
                    .spacing(13.0),
                row![
                    text(t!("maze-named", number = maze, name = words::maze_name(maze)))
                        .style(small()),
                    spacer(),
                    button(AppCommand::ShowMazes),
                ]
                .spacing(8.0)
                .align(Align::Center),
                about(best_so_far(window)),
            ]
        }
        Mode::Today => col![about(t!("today-about"))],
        Mode::Two => col![about(t!("two-about")), about(t!("two-keys"))],
    }
    .spacing(11.0)
}

fn small() -> TextStyle {
    TextStyle::body().size(12.5)
}

/// The best score for the choices that show, and its day.
fn best_so_far(window: &Meander) -> Text {
    let book = window.book.get();
    let choice = window.choice(None);
    if let Choice::Classic { size, edges, speed } = choice
        && let Some(best) = book.results.classic_best(size, edges, speed).first()
    {
        return match best.when {
            Some((_, day)) => {
                t!("best-for-on", points = best.points, day = format::long_month_day(day))
            }
            None => t!("best-for", points = best.points),
        };
    }
    match book.results.best(choice) {
        0 => t!("best-for-none"),
        points => t!("best-for", points = points),
    }
}

/// The buttons, and under them how the game under way came to wait here: on
/// a plate of this width where the page is small and the hedge under it.
fn starts(window: &Meander, plate_width: Option<f64>) -> Element<AppCommand> {
    let words = going_on(window);
    let words = match plate_width {
        Some(width) => words.map(|words| plate(words, width)),
        None => words,
    };
    col![buttons(window), words].spacing(14.0)
}

/// Go on where there is a game under way, and New game.
fn buttons(window: &Meander) -> Element<AppCommand> {
    let new = button(AppCommand::NewGame(None)).control_size(ControlSize::Scene);
    let under_way = window.book.get().under_way().cloned();
    let Some(game) = under_way else {
        return wrap![
            button(AppCommand::NewGame(None))
                .prominent()
                .control_size(ControlSize::Scene)
                .initial_focus()
                .id("onward")
        ];
    };
    let seen = game.seen();
    let go_on = match (&seen.maze, game.choice()) {
        (Some(maze), _) => AppCommand::GoOnIn { maze: maze.number },
        (None, Choice::Two) => AppCommand::GoOn,
        (None, _) => AppCommand::GoOnWith { points: seen.score },
    };
    let go_on = button(go_on).prominent().control_size(ControlSize::Scene);
    wrap![go_on.initial_focus().id("onward"), new].spacing(10.0)
}

/// How the game under way came to wait here.
fn going_on(window: &Meander) -> Option<Element<AppCommand>> {
    let book = window.book.get();
    let words = match (book.under_way(), book.was_closed) {
        (None, _) => return None,
        (Some(_), true) => t!("was-closed"),
        (Some(_), false) => t!("waits-here"),
    };
    Some(text(words).style(small()).into_element())
}

/// Today's garden: the last seven days, and today's best.
fn today(window: &Meander) -> Element<AppCommand> {
    let book = window.book.get();
    let today = system::today();
    let done = |day: Date| book.results.day(day).is_some();
    let count = system::week_of(today).filter(|&day| done(day)).count();
    let week = week(today).marked(book.results.days.iter().map(|day| day.day));
    let about = match book.results.day(today) {
        Some(day) => t!("today-best", points = Day::best(day), days = count),
        None => t!("today-none", days = count),
    };
    col![
        heading(t!("today"), Some(words::day(today))),
        week,
        text(about).style(small()).color(Token::Muted),
    ]
    .spacing(6.0)
}

fn heading(title: Text, about: Option<Text>) -> Element<AppCommand> {
    row![
        text(title)
            .style(TextStyle::body().size(13.5).weight(Weight::Semibold))
            .into_element()
            .heading_level(2),
        about.map(|about| {
            text(about).style(TextStyle::body().size(12.0)).color(Token::Muted).max_lines(2)
        }),
    ]
    .spacing(8.0)
    .align(Align::Baseline)
}

/// The best scores of the way to play that is chosen. Two players have
/// none.
fn best(window: &Meander) -> Option<Element<AppCommand>> {
    let book = window.book.get();
    let choice = window.choice(None);
    let rows: Vec<(Text, u32)> = match choice {
        Choice::Classic { size, edges, speed } => {
            let list = book.results.classic_best(size, edges, speed).iter();
            let day = |best: &Best| {
                best.when.map_or_else(|| t!("earlier"), |(_, day)| format::long_month_day(day))
            };
            list.map(|best| (day(best), best.points)).collect()
        }
        Choice::Maze { .. } => {
            let of = |speed: &Speed| (speed.label(), book.results.maze_best(*speed));
            Speed::all().iter().map(of).filter(|best| best.1 > 0).collect()
        }
        Choice::Today { .. } => {
            let mut days: Vec<_> = book
                .results
                .days
                .iter()
                .map(|day| (format::long_month_day(day.day), day.first))
                .collect();
            days.sort_by_key(|day| std::cmp::Reverse(day.1));
            days
        }
        Choice::Two => return None,
    };
    let list = if rows.is_empty() {
        text(t!("no-games-yet")).style(small()).color(Token::Muted).into_element()
    } else {
        col(rows.into_iter().take(SHOWN).enumerate().map(|(at, (label, points))| {
            row![
                text(format::number(at as u32 + 1))
                    .style(small())
                    .color(Token::Muted)
                    .width(Length::Fixed(14.0)),
                text(label).style(small()),
                spacer(),
                text(format::number(points))
                    .style(small().weight(Weight::Semibold).numerals(Numerals::Tabular)),
            ]
            .spacing(6.0)
            .read_as_one()
            .key(at)
        }))
        .spacing(3.0)
    };
    let about = match choice {
        Choice::Classic { size, edges, speed } => Some(t!(
            "three-choices",
            speed = speed.label(),
            edges = edges.label(),
            size = size.label()
        )),
        _ => None,
    };
    let title = match choice {
        Choice::Maze { .. } => t!("best-scores"),
        _ => t!("best-gardens"),
    };
    Some(col![heading(title, about), list].spacing(7.0))
}
