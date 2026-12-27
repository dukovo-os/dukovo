// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip over the garden: what counts at the start, the game's name in
//! the middle, Pause and the Game menu at the end. It stands on the window's
//! own glass, and in full screen on a plate over the hedge, whose leaves
//! alone would be hard to read words on.
//!
//! In a narrower window the parts leave one after the other: the name
//! first, then the best score, then the length and the tries, then Pause,
//! which is in the Game menu too. The score and the menu stay.

use dukui::layout::Room;
use dukui::menu;
use dukui::prelude::*;
use dukui::{BRAND_FAMILY, Weight};

use super::window::{AppCommand, Meander, Played};
use super::words;
use crate::rules::{self, Choice, Player};

/// How high the strip is.
pub(super) const HIGH: f64 = 42.0;

/// The narrowest strips that have the name, the best score or the maze's
/// berries, the length or the tries, and the button beside the menu.
const NAMED: f64 = 690.0;
const WITH_BEST: f64 = 500.0;
const WITH_LENGTH: f64 = 420.0;
const WITH_BUTTON: f64 = 345.0;

/// The strip of the game in the garden. What it stands on is the page's.
pub(super) fn strip() -> Element<AppCommand> {
    responsive(|window: &Meander, room: Room| match &window.played {
        Some(played) => of(window, played, room.width()),
        None => Element::empty(),
    })
    .height(Length::Fixed(HIGH))
}

fn of(window: &Meander, played: &Played, width: f64) -> Element<AppCommand> {
    // The name of a maze and the round of two players are what the game is
    // about; the choices of the other ways to play are said in passing.
    let titled =
        window.note.is_none() && matches!(played.game.choice(), Choice::Maze { .. } | Choice::Two);
    let name = window.note.clone().unwrap_or_else(|| {
        let name = name(played);
        if played.seen.helped { t!("with-help", game = name) } else { name }
    });
    let named = width >= NAMED || (window.note.is_some() && width >= WITH_LENGTH);
    let values = if named && window.note.is_some() { 1 } else { values_for(width) };
    let counts = counts(window, played).into_iter().take(values);
    row![
        row(counts.enumerate().map(|(at, (label, value))| figure(label, value).key(at)))
            .spacing(18.0),
        spacer(),
        named.then(|| text(name).style(name_style(titled)).single_line()),
        named.then(|| if titled { spacer() } else { Element::empty().width(Length::Fixed(18.0)) }),
        (width >= WITH_BUTTON).then(|| beside(played, width >= WITH_BEST)),
        menu_button(t!("game-menu"), Meander::game_menu),
    ]
    .spacing(8.0)
    .align(Align::Center)
    .padding(Inset::of(0.0, 0.0).start(12.0).end(10.0).bottom(2.0))
}

/// The words of the middle of the strip, `titled` or in passing.
fn name_style(titled: bool) -> TextStyle {
    if titled {
        TextStyle::body().font(BRAND_FAMILY).size(13.5).weight(Weight::Semibold)
    } else {
        TextStyle::body().size(12.5)
    }
}

/// The button beside the menu: what the person wants most as the game
/// stands, with its key where there is room.
fn beside(played: &Played, with_key: bool) -> Element<AppCommand> {
    if played.is_over() {
        return button(AppCommand::GoHome).into_element();
    }
    if played.paused {
        return button(AppCommand::GoOn).into_element();
    }
    let pause = button(AppCommand::Pause);
    if !with_key {
        return pause.into_element();
    }
    let key = text(t!("key-space")).style(TextStyle::body().size(11.0)).color(Token::Muted);
    pause.content(row![text(t!("pause")), key].spacing(6.0).align(Align::Baseline)).into_element()
}

fn values_for(width: f64) -> usize {
    match width {
        _ if width >= WITH_BEST => 3,
        _ if width >= WITH_LENGTH => 2,
        _ => 1,
    }
}

/// What counts in the game, what matters most first.
fn counts(window: &Meander, played: &Played) -> Vec<(Text, Text)> {
    let seen = &played.seen;
    let number = |number: u32| format::number(number);
    let score = (t!("score"), number(seen.score));
    let length = seen.snakes.first().map_or(0, |snake| snake.parts.len() as u32);
    let best = window.book.get().results.best_with(played.game.choice(), seen);
    if played.game.choice() == Choice::Two {
        let eaten = |player: Player| {
            seen.snakes.iter().find(|snake| snake.player == player).map_or(0, |snake| snake.eaten)
        };
        return vec![
            (t!("leaf"), number(eaten(Player::Leaf))),
            (t!("river"), number(eaten(Player::River))),
        ];
    }
    // Those of this maze alone, which its gates count too.
    let eaten = seen.snakes.first().map_or(0, |snake| snake.eaten);
    match (&seen.maze, seen.wanted) {
        (Some(maze), Some(wanted)) => vec![
            score,
            (t!("berries"), t!("some-of", count = eaten.min(wanted), of = wanted)),
            (t!("tries"), number(u32::from(maze.tries))),
        ],
        _ => vec![score, (t!("best"), number(best)), (t!("length"), number(length))],
    }
}

/// What the middle of the strip says of the game.
fn name(played: &Played) -> Text {
    let seen = &played.seen;
    if let Some(maze) = &seen.maze {
        return t!("maze-named", number = maze.number, name = words::maze_name(maze.number));
    }
    if played.game.choice() == Choice::Two {
        let over = u8::from(!played.is_on());
        let round = 1 + seen.snakes.iter().map(|snake| snake.rounds).sum::<u8>() - over;
        // Two rounds win, so the third is the last.
        let rounds = 2 * rules::ROUNDS_TO_WIN - 1;
        return t!(
            "first-to",
            berries = rules::ROUND_BERRIES,
            round = round.clamp(1, rounds),
            rounds = rounds
        );
    }
    words::choice(played.game.choice())
}

impl Meander {
    /// The Game menu: everything that can be done in the garden.
    pub(super) fn game_menu(&self) -> Menu<AppCommand> {
        menu![
            t!("game-menu"),
            menu::item(AppCommand::NewGame(None)),
            menu::item(AppCommand::NewToday),
            menu::item(AppCommand::StartAgain),
            menu::separator(),
            menu::item(AppCommand::Pause),
            menu::item(AppCommand::WhereIsBerry),
            menu::separator(),
            menu::item(AppCommand::ShowMazes),
            menu::item(AppCommand::ShowDays),
            menu::item(AppCommand::ShowStatistics),
            menu::item(AppCommand::SavePicture),
            menu::separator(),
            menu::item(Standard::FullScreen),
            menu::item(Standard::Preferences),
            menu::item(AppCommand::HowToPlay),
            menu::separator(),
            menu::item(AppCommand::GoHome),
        ]
    }
}
