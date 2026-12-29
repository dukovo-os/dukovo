// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages with sample games, for `dukovo preview`.

use dukui::prelude::*;
use dukui::stored::SetAside;

use super::book::{Book, Kept, Notice};
use super::builder::Builder;
use super::guide::Guide;
use super::play::Played;
use super::settings::{PreferencesWindow, Section};
use super::shelf::Shelf;
use super::statistics::{Kind, Statistics};
use super::walls_page::{Trouble, Why};
use super::window::{Hint, Page, Rubble, Slow};
use super::{of, samples};
use crate::kept::{APP_ID, Results};
use crate::preferences::{Mode, Preferences};
use crate::rules::Speed;
use crate::rules::tests::busiest::drawn;
use crate::walls::{WallError, Wrong};

/// The app with some results and walls, and `mode` chosen.
fn app(mode: Mode, make: fn() -> Rubble) -> App {
    with(mode, Book::with(samples::results()), make)
}

/// The app with `book` and `mode` chosen.
fn with(mode: Mode, book: Book, make: fn() -> Rubble) -> App {
    let chosen = Preferences { mode, level: 8, ..Preferences::default() };
    let app =
        App::new(APP_ID).model(chosen).model(book).model_with(|| Shelf::with(samples::walls()));
    of(app, make)
}

/// The app with a game of level 8 from before it started.
fn going_on(make: fn() -> Rubble) -> App {
    let kept = samples::kept(samples::played(65));
    with(Mode::Journey, Book::with(samples::results()).since_before(kept), make)
}

/// An app whose one window shows `component`, for the windows beside the
/// game's.
fn window<C: Component>(size: (f64, f64), make: fn() -> C) -> App {
    let app = App::new(APP_ID).model(Preferences::default());
    let app =
        app.model(Book::with(samples::results())).model_with(|| Shelf::with(samples::walls()));
    app.window(move || Window::new(make()).size(size.0, size.1))
}

/// The window with `kept` in the field.
fn field(kept: Kept, change: impl FnOnce(&mut Played)) -> Rubble {
    let mut played = Played::new(1, kept);
    change(&mut played);
    let mut window = Rubble::new();
    (window.page, window.played) = (Page::Field, Some(played));
    window
}

#[dukui::preview]
pub(super) fn home() -> App {
    app(Mode::Journey, Rubble::new)
}

#[dukui::preview]
pub(super) fn home_going_on() -> App {
    going_on(Rubble::new)
}

#[dukui::preview]
pub(super) fn walls() -> App {
    app(Mode::Walls, || {
        let mut window = Rubble::new();
        window.walls_chosen.select("two-towers".to_owned());
        window
    })
}

#[dukui::preview]
pub(super) fn no_walls() -> App {
    let book = Book::with(Results::default());
    let chosen = Preferences { mode: Mode::Walls, ..Preferences::default() };
    of(App::new(APP_ID).model(chosen).model(book).model_with(|| Shelf::with([])), Rubble::new)
}

#[dukui::preview]
pub(super) fn play() -> App {
    app(Mode::Journey, || field(samples::kept(samples::played(30)), |played| played.moves = true))
}

/// Seven bricks on their way down, as the design draws a game.
#[dukui::preview]
pub(super) fn falling() -> App {
    app(Mode::Journey, || {
        field(samples::kept(drawn()), |played| {
            played.moves = true;
        })
    })
}

/// The effects are left out from now on, since frames came late.
#[dukui::preview]
pub(super) fn slow() -> App {
    app(Mode::Journey, || {
        let mut window = field(samples::kept(drawn()), |played| played.moves = true);
        window.slow = Slow::Told;
        window
    })
}

#[dukui::preview]
pub(super) fn paused() -> App {
    app(Mode::Journey, || field(samples::kept(samples::played(30)), |played| played.paused = true))
}

#[dukui::preview]
pub(super) fn ended() -> App {
    let mut results = samples::results();
    let game = samples::lost();
    let recorded = results.record(&game.seen(), game.choice(), None, samples::december(25));
    with(Mode::Journey, Book::with(results).after(recorded), || {
        field(samples::kept(samples::lost()), |_| ())
    })
}

#[dukui::preview]
pub(super) fn cleared() -> App {
    app(Mode::Journey, || field(samples::kept(samples::cleared()), |_| ()))
}

#[dukui::preview]
pub(super) fn first_start() -> App {
    app(Mode::Journey, || {
        let mut window = field(samples::kept(samples::game(samples::journey(1))), |_| ());
        window.hint = Hint::First;
        window
    })
}

/// The field with the offer of help, after three games were lost quickly.
#[dukui::preview]
pub(super) fn help_offer() -> App {
    app(Mode::Journey, || {
        let mut window = field(samples::kept(samples::game(samples::journey(2))), |_| ());
        window.hint = Hint::Help;
        window
    })
}

/// The builder with a castle that stands on nothing.
#[dukui::preview]
pub(super) fn builder() -> App {
    app(Mode::Walls, || {
        let (id, wall) = samples::walls().swap_remove(0);
        let mut window = Rubble::new();
        let mut builder = Builder::new(Some(id), wall);
        builder.shows_its_faults();
        (window.page, window.builder) = (Page::Builder, Some(Part::new(builder)));
        window
    })
}

/// The best scores of the earlier version were taken over.
#[dukui::preview]
pub(super) fn earlier() -> App {
    let book = Book::with(Results::default()).telling(Notice::Earlier);
    with(Mode::Journey, book, Rubble::new)
}

/// A file with too many rows was opened.
#[dukui::preview]
pub(super) fn trouble() -> App {
    app(Mode::Walls, || {
        let mut window = Rubble::new();
        let why = Why::Wrong(WallError { line: 19, what: Wrong::TooManyRows { rows: 41 } });
        window.trouble = Some(Trouble { file: "tower.rubble".to_owned(), why });
        window
    })
}

/// The game is in another window.
#[dukui::preview]
pub(super) fn elsewhere() -> App {
    with(Mode::Journey, Book::with(Results::default()).elsewhere(), Rubble::new)
}

/// The results were damaged, and yesterday's are in use.
#[dukui::preview]
pub(super) fn damaged() -> App {
    let name = "results.damaged.toml".to_owned();
    let aside = SetAside { file: "results", name, yesterday: true };
    with(Mode::Journey, Book::with(samples::results()).telling(Notice::Aside(aside)), || {
        field(samples::kept(samples::game(samples::journey(1))), |_| ())
    })
}

/// The question before a new game takes the place of the one under way.
#[dukui::preview]
pub(super) fn question() -> App {
    going_on(|| {
        let mut window = Rubble::new();
        window.asks_about(samples::journey(1));
        window
    })
}

#[dukui::preview]
pub(super) fn statistics() -> App {
    window((760.0, 520.0), || Statistics::of(Kind::All, Speed::Normal))
}

#[dukui::preview]
pub(super) fn statistics_of_the_journey() -> App {
    window((760.0, 520.0), || Statistics::of(Kind::Journey, Speed::Normal))
}

#[dukui::preview]
pub(super) fn preferences_for_playing() -> App {
    window((640.0, 480.0), || PreferencesWindow::at(Section::Playing))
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
    window((420.0, 480.0), || Guide)
}
