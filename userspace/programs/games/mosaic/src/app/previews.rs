// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages with sample boards, for `dukovo preview`.

use std::sync::Arc;
use std::time::Duration;

use dukui::prelude::*;
use dukui::stored::SetAside;

use super::book::{Book, Notice};
use super::days::Days;
use super::guide::Guide;
use super::play::{Played, Reason, Winning};
use super::settings::{PreferencesWindow, Section};
use super::shelf::Shelf;
use super::statistics::{Sheet, Statistics};
use super::window::{Choice, Mosaic, Page};
use super::{of, samples};
use crate::kept::{APP_ID, Results};
use crate::preferences::{BoardSize, Preferences};
use crate::rules::{Cell, Game, Kind, Size, Why};
use crate::say;

/// The app with some results and the boards of `size` chosen.
fn app(size: BoardSize, make: fn() -> Mosaic) -> App {
    with(size, Book::with(samples::results()), make)
}

/// The app with `book` and the boards of `size` chosen.
fn with(size: BoardSize, book: Book, make: fn() -> Mosaic) -> App {
    let app = App::new(APP_ID).model(Preferences { size, ..Preferences::default() });
    of(app.model(book), make)
}

/// The app with a board under way from before it started.
fn going_on(make: fn() -> Mosaic) -> App {
    let game = samples::played(Size::Medium, 7, samples::KOI, 0.7, 190);
    with(BoardSize::Medium, Book::with(samples::results()).since_before(game), make)
}

/// An app whose one window shows `component`, for the windows beside the
/// game's.
fn window<C: Component>(size: (f64, f64), make: fn() -> C) -> App {
    let book = Book::with(samples::results());
    let app = App::new(APP_ID).model(Preferences::default()).model(book);
    app.window(move || Window::new(make()).size(size.0, size.1))
}

/// The window with `game` on the table.
fn table(game: Arc<Game>, change: impl FnOnce(&mut Played)) -> Mosaic {
    let mut played = Played::new(1, game);
    change(&mut played);
    let mut window = Mosaic::new();
    (window.page, window.played) = (Page::Board, Some(played));
    window
}

/// The window with a board that was lost, and why.
fn over((game, why): (Arc<Game>, Why)) -> Mosaic {
    table(game, |played| {
        played.reason = Reason::Told(Arc::new(say::why(&played.seen, &why)));
    })
}

#[dukui::preview]
pub(super) fn home() -> App {
    going_on(Mosaic::new)
}

#[dukui::preview]
pub(super) fn home_for_a_size_of_ones_own() -> App {
    app(BoardSize::Yours, Mosaic::new)
}

#[dukui::preview]
pub(super) fn first_home() -> App {
    with(BoardSize::Medium, Book::with(Results::default()), Mosaic::new)
}

#[dukui::preview]
pub(super) fn large() -> App {
    app(BoardSize::Large, || {
        table(samples::played(Size::Large, 26, samples::MOON_BAY, 0.56, 161), |played| {
            (played.ring, played.has_ring) = (Cell { x: 9, y: 8 }, true);
        })
    })
}

#[dukui::preview]
pub(super) fn small() -> App {
    app(BoardSize::Small, || {
        table(samples::played(Size::Small, 5, samples::HERON, 0.7, 80), |_| ())
    })
}

#[dukui::preview]
pub(super) fn won() -> App {
    won_after(|| won_for(2_000))
}

/// The picture as it spreads from the tile opened last.
#[dukui::preview]
pub(super) fn winning() -> App {
    won_after(|| won_for(400))
}

/// The window so many milliseconds after the day's board was cleared.
fn won_for(milliseconds: u64) -> Mosaic {
    let (game, last) = samples::today_won();
    let winning = Winning::after(last, Duration::from_millis(milliseconds));
    table(game, |played| played.winning = Some(winning))
}

fn won_after(make: fn() -> Mosaic) -> App {
    let mut results = samples::results();
    let (game, _) = samples::today_won();
    let recorded = results.record(&game.seen(), samples::december(25));
    with(BoardSize::Medium, Book::with(results).after(recorded), make)
}

#[dukui::preview]
pub(super) fn lost() -> App {
    app(BoardSize::Medium, || over(samples::lost()))
}

#[dukui::preview]
pub(super) fn unlucky() -> App {
    app(BoardSize::Small, || over(samples::unlucky()))
}

#[dukui::preview]
pub(super) fn paused() -> App {
    app(BoardSize::Small, || {
        table(samples::played(Size::Small, 5, samples::HERON, 0.5, 80), |played| {
            played.paused = true
        })
    })
}

#[dukui::preview]
pub(super) fn first_start() -> App {
    app(BoardSize::Small, || {
        let game = Game::new(Size::Small, Kind::NoGuess, 5, 0);
        let mut window = table(Arc::new(game), |_| {});
        window.is_first = true;
        window
    })
}

/// A board that an AI client made moves on.
#[dukui::preview]
pub(super) fn helped() -> App {
    app(BoardSize::Small, || {
        let mut game = Game::clone(&samples::played(Size::Small, 5, samples::HERON, 0.6, 80));
        game.mark_helped();
        table(Arc::new(game), |_| ())
    })
}

/// The board is in another window.
#[dukui::preview]
pub(super) fn elsewhere() -> App {
    with(BoardSize::Medium, Book::with(Results::default()).elsewhere_now(), Mosaic::new)
}

/// The results were damaged, and yesterday's are in use.
#[dukui::preview]
pub(super) fn damaged() -> App {
    let name = "results.damaged.toml".to_owned();
    let aside = SetAside { file: "results", name, yesterday: true };
    let book = Book::with(samples::results()).telling(Notice::Aside(aside));
    with(BoardSize::Small, book, || {
        table(Arc::new(Game::new(Size::Small, Kind::NoGuess, 5, 0)), |_| ())
    })
}

/// The question before a new board takes the place of the one under way.
#[dukui::preview]
pub(super) fn question() -> App {
    going_on(|| {
        let mut window = Mosaic::new();
        window.asks = Some(Choice::New(BoardSize::Medium));
        window
    })
}

#[dukui::preview]
pub(super) fn statistics() -> App {
    window((760.0, 520.0), || Statistics::new(BoardSize::Medium, Kind::NoGuess))
}

#[dukui::preview]
pub(super) fn best_times() -> App {
    window((760.0, 520.0), || Statistics::of(Sheet::Times, BoardSize::Medium, Kind::NoGuess))
}

#[dukui::preview]
pub(super) fn pictures() -> App {
    window((350.0, 520.0), Shelf::new)
}

#[dukui::preview]
pub(super) fn picture() -> App {
    window((350.0, 520.0), || Shelf::with(samples::LIGHTHOUSE))
}

#[dukui::preview]
pub(super) fn preferences_for_playing() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Playing))
}

#[dukui::preview]
pub(super) fn preferences_for_the_look() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Look))
}

#[dukui::preview]
pub(super) fn preferences_for_keys() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Keys))
}

#[dukui::preview]
pub(super) fn how_to_play() -> App {
    window((420.0, 470.0), || Guide)
}

#[dukui::preview]
pub(super) fn days() -> App {
    window((440.0, 520.0), || Days::alone(samples::december(25)))
}
