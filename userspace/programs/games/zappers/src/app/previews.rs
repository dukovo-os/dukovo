// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages with sample games, for `dukovo preview`.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::stored::SetAside;

use super::book::{Book, Notice};
use super::guide::Guide;
use super::settings::{PreferencesWindow, Section};
use super::statistics::{Kind, Statistics};
use super::window::{Hint, Page, Played, Slow, Zappers};
use super::{of, samples};
use crate::kept::{APP_ID, Results};
use crate::preferences::Preferences;
use crate::rules::{Boss, Game, Speed};

/// The app with some results.
fn app(make: fn() -> Zappers) -> App {
    with(Book::with(samples::results()), make)
}

/// The app with `book`.
fn with(book: Book, make: fn() -> Zappers) -> App {
    of(App::new(APP_ID).model(Preferences::default()).model(book), make)
}

/// The app with a game in stage 12 from before it started.
fn going_on(make: fn() -> Zappers) -> App {
    let game = samples::long_game();
    with(Book::with(samples::results()).since_before(game), make)
}

/// An app whose one window shows `component`, for the windows beside the
/// game's.
fn window<C: Component>(size: (f64, f64), make: fn() -> C) -> App {
    let book = Book::with(samples::results());
    let app = App::new(APP_ID).model(Preferences::default()).model(book);
    app.window(move || Window::new(make()).size(size.0, size.1))
}

/// The window with `game` in the field.
fn field(game: Arc<Game>, change: impl FnOnce(&mut Played)) -> Zappers {
    let mut played = Played::new(1, game);
    change(&mut played);
    let mut window = Zappers::new();
    (window.page, window.played) = (Page::Field, Some(played));
    window
}

#[dukui::preview]
pub(super) fn home() -> App {
    going_on(Zappers::new)
}

/// The first start of all.
#[dukui::preview]
pub(super) fn home_at_first() -> App {
    with(Book::with(Results::default()), Zappers::new)
}

#[dukui::preview]
pub(super) fn home_with_the_whole_sky() -> App {
    with(Book::with(samples::whole_sky()), Zappers::new)
}

/// A stage as it is flown, with drones that dive and shots.
#[dukui::preview]
pub(super) fn play() -> App {
    app(|| field(samples::flown(), |_| ()))
}

/// The effects are left out from now on, since frames came late.
#[dukui::preview]
pub(super) fn slow() -> App {
    app(|| {
        let mut window = field(samples::flown(), |_| ());
        window.slow = Slow::Told;
        window
    })
}

/// The game against each of the bosses.
#[dukui::preview]
pub(super) fn lantern() -> App {
    app(|| field(samples::fight(Boss::Lantern), |_| ()))
}

#[dukui::preview]
pub(super) fn loom() -> App {
    app(|| field(samples::fight(Boss::Loom), |_| ()))
}

#[dukui::preview]
pub(super) fn orrery() -> App {
    app(|| field(samples::fight(Boss::Orrery), |_| ()))
}

#[dukui::preview]
pub(super) fn zenith() -> App {
    app(|| field(samples::fight(Boss::Zenith), |_| ()))
}

#[dukui::preview]
pub(super) fn paused() -> App {
    app(|| field(samples::flown(), |played| played.paused = true))
}

/// The card of a stage that is cleared, before the next one begins.
#[dukui::preview]
pub(super) fn cleared() -> App {
    app(|| field(samples::between(), |_| ()))
}

/// A stage that was played alone and cleared.
#[dukui::preview]
pub(super) fn cleared_alone() -> App {
    app(|| field(samples::cleared(8), |_| ()))
}

#[dukui::preview]
pub(super) fn ended() -> App {
    let mut results = samples::few_results();
    let game = samples::lost();
    let recorded = results.record(&game.seen(), game.choice(), samples::december(25));
    with(Book::with(results).after(recorded), || field(samples::lost(), |_| ()))
}

#[dukui::preview]
pub(super) fn first_start() -> App {
    with(Book::with(Results::default()), || {
        let mut window = field(Arc::new(samples::game(samples::STAGES)), |_| ());
        window.hint = Hint::First;
        window
    })
}

/// The offer of help, after three games were lost quickly.
#[dukui::preview]
pub(super) fn help_offer() -> App {
    app(|| {
        let mut window = field(Arc::new(samples::game(samples::STAGES)), |_| ());
        window.hint = Hint::Help;
        window
    })
}

/// The game is in another window.
#[dukui::preview]
pub(super) fn elsewhere() -> App {
    with(Book::with(Results::default()).elsewhere_now(), Zappers::new)
}

/// The results were damaged, and yesterday's are in use.
#[dukui::preview]
pub(super) fn damaged() -> App {
    let name = "results.damaged.toml".to_owned();
    let aside = SetAside { file: "results", name, yesterday: true };
    with(Book::with(samples::results()).telling(Notice::Aside(aside)), Zappers::new)
}

/// The question before a new game takes the place of the one under way.
#[dukui::preview]
pub(super) fn question() -> App {
    going_on(|| {
        let mut window = Zappers::new();
        window.asks = Some(samples::STAGES);
        window
    })
}

#[dukui::preview]
pub(super) fn statistics() -> App {
    window((760.0, 520.0), || Statistics::new(Speed::Normal))
}

#[dukui::preview]
pub(super) fn statistics_of_the_stages() -> App {
    window((760.0, 520.0), || Statistics::of(Kind::Stages, Speed::Normal))
}

#[dukui::preview]
pub(super) fn statistics_of_the_sky() -> App {
    window((760.0, 520.0), || Statistics::of(Kind::Sky, Speed::Normal))
}

#[dukui::preview]
pub(super) fn preferences_for_playing() -> App {
    window((640.0, 520.0), || PreferencesWindow::at(Section::Playing))
}

#[dukui::preview]
pub(super) fn preferences_for_the_look() -> App {
    window((640.0, 520.0), || PreferencesWindow::at(Section::Look))
}

#[dukui::preview]
pub(super) fn preferences_for_keys() -> App {
    window((640.0, 520.0), || PreferencesWindow::at(Section::Keys))
}

#[dukui::preview]
pub(super) fn preferences_for_help() -> App {
    window((640.0, 520.0), || PreferencesWindow::at(Section::Help))
}

#[dukui::preview]
pub(super) fn how_to_play() -> App {
    window((460.0, 400.0), || Guide)
}
