// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages with sample games, for `dukovo preview`.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::stored::SetAside;

use super::book::{Book, Notice};
use super::days::Days;
use super::guide::Guide;
use super::played::{Played, Stands};
use super::settings::PreferencesWindow;
use super::statistics::Statistics;
use super::window::{Next, Page, Suits};
use super::{of, samples};
use crate::kept::{APP_ID, Game};
use crate::preferences::Preferences;
use crate::rules::{Kind, Move, Pile, Suit};
use crate::solver::Winnable;

/// The app with some results, two games under way and `kind` chosen.
fn app(kind: Kind, make: fn() -> Suits) -> App {
    with(kind, book(), make)
}

fn book() -> Book {
    Book::with(samples::results())
        .playing(samples::played(samples::KLONDIKE, 6, 58))
        .playing(samples::played(samples::FREE_CELL, 40_128, 34))
}

fn with(kind: Kind, book: Book, make: fn() -> Suits) -> App {
    let app = App::new(APP_ID).model(Preferences { kind, ..Preferences::default() });
    of(app.model(book), make)
}

/// An app whose one window shows `component`, for the windows beside the
/// game's.
fn window<C: Component>(size: (f64, f64), make: fn() -> C) -> App {
    let book = Book::with(samples::results());
    let app = App::new(APP_ID).model(Preferences::default()).model(book);
    app.window(move || Window::new(make()).size(size.0, size.1))
}

/// The window with `game` on the table.
fn table(game: Game, change: impl FnOnce(&mut Played)) -> Suits {
    let mut played = Played::new(1, Arc::new(game));
    change(&mut played);
    let mut window = Suits::new();
    (window.page, window.played) = (Page::Table, Some(played));
    window
}

#[dukui::preview]
pub(super) fn home() -> App {
    app(Kind::Klondike, Suits::new)
}

#[dukui::preview]
pub(super) fn home_for_free_cell() -> App {
    app(Kind::FreeCell, Suits::new)
}

#[dukui::preview]
pub(super) fn home_for_spider() -> App {
    app(Kind::Spider, Suits::new)
}

#[dukui::preview]
pub(super) fn klondike() -> App {
    app(Kind::Klondike, || table(samples::played(samples::KLONDIKE, 6, 58), |_| ()))
}

#[dukui::preview]
pub(super) fn spider() -> App {
    app(Kind::Spider, || table(samples::careless(samples::SPIDER, 3, 34), |_| ()))
}

#[dukui::preview]
pub(super) fn free_cell() -> App {
    app(Kind::FreeCell, || table(samples::played(samples::FREE_CELL, 40_128, 34), |_| ()))
}

#[dukui::preview]
pub(super) fn tri_peaks() -> App {
    app(Kind::TriPeaks, || table(samples::played(samples::TRI_PEAKS, 5, 9), |_| ()))
}

#[dukui::preview]
pub(super) fn pyramid() -> App {
    app(Kind::Pyramid, || table(samples::played(samples::PYRAMID, 3, 0), |_| ()))
}

/// A game in which a client made a move.
#[dukui::preview]
pub(super) fn helped() -> App {
    app(Kind::Klondike, || {
        let mut game = samples::played(samples::KLONDIKE, 6, 58);
        game.history.mark_helped();
        table(game, |_| ())
    })
}

/// A lost game with the last moment to win from.
#[dukui::preview]
pub(super) fn lost() -> App {
    app(Kind::Klondike, || {
        table(samples::careless(samples::KLONDIKE, 12, 400), |played| {
            let moment = played.game.history.at() / 2;
            played.stands = Stands::Lost(Some(Winnable { moment, sure: true }));
        })
    })
}

#[dukui::preview]
pub(super) fn won() -> App {
    let mut results = samples::results();
    let game = samples::played(samples::KLONDIKE, 6, usize::MAX);
    let recorded = results.record(&crate::kept::Ended {
        choice: samples::KLONDIKE,
        number: 6,
        won: true,
        moves: game.history.at() as u32,
        played_ms: 171_000,
        helped: false,
        day: None,
    });
    with(Kind::Klondike, Book::with(results).after(recorded), || {
        let mut game = samples::played(samples::KLONDIKE, 6, usize::MAX);
        game.played_ms = 171_000;
        table(game, |_| ())
    })
}

/// The results were damaged, and yesterday's are in use.
#[dukui::preview]
pub(super) fn damaged() -> App {
    let name = "results.damaged.toml".to_owned();
    let aside = SetAside { file: "results", name, yesterday: true };
    with(Kind::Klondike, book().telling(Notice::Aside(aside)), || {
        table(samples::played(samples::KLONDIKE, 6, 0), |_| ())
    })
}

/// The question before a new game takes the place of the one under way.
#[dukui::preview]
pub(super) fn question() -> App {
    app(Kind::Klondike, || {
        let mut window = Suits::new();
        window.asks = Some(Next::New(Kind::Klondike));
        window
    })
}

/// The move the solver shows.
#[dukui::preview]
pub(super) fn hint() -> App {
    app(Kind::Klondike, || {
        table(samples::played(samples::KLONDIKE, 6, 58), |played| {
            let foundation = Pile::Foundation(Suit::Spades as u8);
            let moves = played.game.history.table().moves();
            let carry = |mv: &&Move| matches!(mv, Move::Carry { to, .. } if *to != foundation);
            played.hint = moves.iter().find(carry).copied();
        })
    })
}

#[dukui::preview]
pub(super) fn statistics() -> App {
    window((760.0, 520.0), || Statistics::of(Kind::Klondike))
}

#[dukui::preview]
pub(super) fn preferences() -> App {
    window((500.0, 420.0), PreferencesWindow::new)
}

#[dukui::preview]
pub(super) fn how_to_play() -> App {
    window((440.0, 480.0), || Guide::of(Kind::Klondike))
}

#[dukui::preview]
pub(super) fn days() -> App {
    window((440.0, 520.0), || Days::alone(samples::december(25)))
}
