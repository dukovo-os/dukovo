// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages with sample games, for `dukovo preview`.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::stored::SetAside;

use super::book::{Book, Notice};
use super::days::Days;
use super::guide::Guide;
use super::settings::{PreferencesWindow, Section};
use super::statistics::{Kind, Statistics};
use super::window::{Hint, Meander, Page, Played};
use super::{of, samples};
use crate::kept::{APP_ID, Place, Results};
use crate::preferences::{Mode, Preferences};
use crate::rules::{BoardSize, Choice, Edges, Game, Speed};

/// The app with some results and the way to play `mode` chosen.
fn app(mode: Mode, make: fn() -> Meander) -> App {
    with(mode, Book::with(samples::results()), make)
}

/// The app with `book` and the way to play `mode` chosen.
fn with(mode: Mode, book: Book, make: fn() -> Meander) -> App {
    let app = App::new(APP_ID).model(Preferences { mode, maze: 12, ..Preferences::default() });
    of(app.model(book), make)
}

/// The app with a game of 320 points from before it started.
fn going_on(make: fn() -> Meander) -> App {
    let book = Book::with(samples::results());
    with(Mode::Classic, book.since_before(samples::played(samples::CLASSIC, 320)), make)
}

/// An app whose one window shows `component`, for the windows beside the
/// game's.
fn window<C: Component>(size: (f64, f64), make: fn() -> C) -> App {
    let book = Book::with(samples::results());
    let app = App::new(APP_ID).model(Preferences::default()).model(book);
    app.window(move || Window::new(make()).size(size.0, size.1))
}

/// The window with `game` in the garden.
fn garden(game: Arc<Game>, change: impl FnOnce(&mut Played)) -> Meander {
    let mut played = Played::new(1, game);
    change(&mut played);
    let mut window = Meander::new();
    (window.page, window.played) = (Page::Garden, Some(played));
    window
}

#[dukui::preview]
fn home() -> App {
    going_on(Meander::new)
}

#[dukui::preview]
fn home_for_mazes() -> App {
    app(Mode::Mazes, Meander::new)
}

#[dukui::preview]
fn mazes() -> App {
    app(Mode::Mazes, || {
        let mut window = Meander::new();
        window.page = Page::Mazes;
        window
    })
}

#[dukui::preview]
fn classic() -> App {
    let make = || garden(samples::played(samples::CLASSIC, 320), |played| played.moves = true);
    app(Mode::Classic, make)
}

#[dukui::preview]
fn maze() -> App {
    app(Mode::Mazes, || {
        let locks = Choice::Maze { number: 12, speed: Speed::Normal };
        garden(samples::played(locks, 40), |played| played.moves = true)
    })
}

#[dukui::preview]
pub(super) fn paused() -> App {
    let make = || garden(samples::played(samples::CLASSIC, 320), |played| played.paused = true);
    app(Mode::Classic, make)
}

#[dukui::preview]
pub(super) fn ended() -> App {
    let mut results = samples::few_results();
    let game = samples::over(&samples::played(samples::CLASSIC, 1520));
    let recorded = results.record(&game.seen(), game.choice(), samples::december(25));
    with(Mode::Classic, Book::with(results).after(recorded), || {
        garden(samples::over(&samples::played(samples::CLASSIC, 1520)), |_| ())
    })
}

#[dukui::preview]
pub(super) fn first_start() -> App {
    app(Mode::Classic, || {
        let mut window = garden(Arc::new(samples::game(samples::CLASSIC)), |_| {});
        window.hint = Hint::First;
        window
    })
}

#[dukui::preview]
pub(super) fn cleared() -> App {
    app(Mode::Mazes, || {
        let locks = Choice::Maze { number: 12, speed: Speed::Normal };
        garden(samples::played(locks, u32::MAX), |_| ())
    })
}

#[dukui::preview]
fn two() -> App {
    let make = || garden(samples::played(Choice::Two, 0), |_| ());
    app(Mode::Two, make)
}

#[dukui::preview]
pub(super) fn round_over() -> App {
    let make = || garden(samples::played(Choice::Two, u32::MAX), |_| ());
    app(Mode::Two, make)
}

/// The garden with the offer of help, after three games were lost quickly.
#[dukui::preview]
pub(super) fn help_offer() -> App {
    app(Mode::Classic, || {
        let mut window = garden(samples::played(samples::CLASSIC, 0), |_| ());
        window.hint = Hint::Help;
        window
    })
}

/// The game is in a terminal.
#[dukui::preview]
pub(super) fn elsewhere() -> App {
    with(Mode::Classic, Book::with(Results::default()).at(Place::Terminal), Meander::new)
}

/// The results were damaged, and yesterday's are in use.
#[dukui::preview]
pub(super) fn damaged() -> App {
    let name = "results.damaged.toml".to_owned();
    let aside = SetAside { file: "results", name, yesterday: true };
    with(Mode::Classic, Book::with(samples::results()).telling(Notice::Aside(aside)), || {
        garden(Arc::new(samples::game(samples::CLASSIC)), |_| ())
    })
}

/// The question before a new game takes the place of the one under way.
#[dukui::preview]
pub(super) fn question() -> App {
    going_on(|| {
        let mut window = Meander::new();
        window.asks = Some(samples::CLASSIC);
        window
    })
}

#[dukui::preview]
pub(super) fn statistics() -> App {
    window((760.0, 520.0), || Statistics::new(Speed::Normal, Edges::Walls, BoardSize::Medium))
}

#[dukui::preview]
pub(super) fn statistics_of_classic() -> App {
    window((760.0, 520.0), || {
        Statistics::of(Kind::Classic, Speed::Normal, Edges::Walls, BoardSize::Medium)
    })
}

#[dukui::preview]
fn preferences_for_playing() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Playing))
}

#[dukui::preview]
fn preferences_for_the_look() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Look))
}

#[dukui::preview]
pub(super) fn preferences_for_keys() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Keys))
}

#[dukui::preview]
pub(super) fn preferences_for_help() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Help))
}

#[dukui::preview]
pub(super) fn how_to_play() -> App {
    window((420.0, 470.0), || Guide)
}

#[dukui::preview]
pub(super) fn days() -> App {
    window((440.0, 520.0), || Days::alone(samples::december(25)))
}
