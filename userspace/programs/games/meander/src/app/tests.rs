// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it: its pages as they look, a game by the
//! keys ([`play`]), what is kept and the terminal beside it ([`files`]),
//! and what an AI client can do ([`clients`]).

mod clients;
mod files;
mod play;

use std::sync::Arc;
use std::time::Duration;

use dukui::prelude::*;
use dukui::stored;
use dukui::style::Scheme;
use dukui::testing::{Direction, Role, TestApp, Variants, json};
use dukui::widget::KeyCode;

use super::book::BookCommand;
use super::window::AppCommand;
use super::{meander, previews, samples};
use crate::kept::Results;
use crate::preferences::{Mode, PreferencesCommand};
use crate::rules::Game;

/// How the game stands, as the app's own query says it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Standing {
    page: String,
    game: Option<String>,
    score: u32,
    paused: bool,
    helped: bool,
    says: Vec<String>,
}

fn status(app: &mut TestApp) -> Standing {
    app.query_id("meander.status", json!({})).expect("the window answers")
}

/// The app on its home page, in a window as large as the design's, on the day
/// its pictures show.
fn app() -> TestApp {
    at_home(TestApp::new(meander()))
}

/// `app` on its home page: at the first start of all it opens on a game.
fn at_home(app: TestApp) -> TestApp {
    let mut app = at_evening(app);
    app.run(AppCommand::GoHome);
    app.settle();
    app
}

/// `app` on the design's evening, once its files are read.
fn at_evening(mut app: TestApp) -> TestApp {
    app.set_now(samples::december(25).at(Time::new(21, 41)));
    app.resize(924, 578);
    app.settle();
    app
}

/// The app where these `results` are kept.
fn with_book(results: &Results) -> TestApp {
    let app = TestApp::new(meander());
    stored::write(&app.data_folder(), results).expect("they are written");
    at_evening(app)
}

/// The app with a new game in Classic, whose snake moves up.
fn moving() -> TestApp {
    let mut app = app();
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused, "the snake moves");
    app
}

/// A game of over a minute.
fn long_game() -> Arc<Game> {
    let game = samples::played(samples::CLASSIC, 700);
    assert!(game.seen().played_ms > 60_000, "{} ms", game.seen().played_ms);
    game
}

fn with_results() -> TestApp {
    let mut app = with_book(&samples::results());
    app.run(BookCommand::Keep(samples::played(samples::CLASSIC, 320)));
    app.settle();
    app
}

#[test]
fn home_shows_the_ways_the_choices_and_the_best() {
    let mut app = with_results();
    app.snapshot_in("home", Variants::SCHEMES);
}

#[test]
fn the_garden_has_its_strip_and_waits_for_a_turn() {
    let mut app = with_results();
    app.resize(760, 632);
    app.run(AppCommand::ReplaceGame(Some(Mode::Classic)));
    app.settle();
    app.snapshot("garden");
}

#[test]
fn the_mazes_show_as_they_lie() {
    let mut app = with_results();
    app.run(PreferencesCommand::Maze(12));
    app.run(AppCommand::ShowMazes);
    app.settle();
    app.snapshot("mazes");
}

/// Every other page and state, by its preview. The home page and the garden
/// have all the colors, so the other schemes are theirs.
#[test]
fn every_page_and_state() {
    type State = (&'static str, fn() -> App, (u32, u32));
    let states: [State; 15] = [
        ("paused", previews::paused, (760, 560)),
        ("ended", previews::ended, (760, 560)),
        ("cleared", previews::cleared, (760, 560)),
        ("round-over", previews::round_over, (760, 560)),
        ("first-start", previews::first_start, (480, 400)),
        ("help-offer", previews::help_offer, (480, 400)),
        ("elsewhere", previews::elsewhere, (480, 400)),
        ("damaged", previews::damaged, (480, 400)),
        ("question", previews::question, (924, 578)),
        ("statistics", previews::statistics, (760, 520)),
        ("statistics-classic", previews::statistics_of_classic, (760, 520)),
        ("days", previews::days, (440, 520)),
        ("preferences-keys", previews::preferences_for_keys, (640, 480)),
        ("preferences-help", previews::preferences_for_help, (640, 480)),
        ("how-to-play", previews::how_to_play, (420, 470)),
    ];
    for (name, make, (width, height)) in states {
        let mut app = at_evening(TestApp::new(make()));
        app.resize(width, height);
        app.settle();
        app.snapshot(name);
        app.check_accessibility();
    }
}

#[test]
fn a_narrow_window_large_words_and_words_from_the_right() {
    let mut app = with_results();
    app.resize(424, 600);
    app.snapshot("home-narrow");
    app.resize(924, 578);
    app.snapshot_in("home", Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
    app.run(AppCommand::ReplaceGame(Some(Mode::Classic)));
    app.press_code(KeyCode::ArrowUp);
    app.press("Space");
    app.resize(760, 640);
    app.settle();
    app.snapshot_in("paused", Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
}

/// The strip keeps what matters most as the window gets narrower, and the
/// menu has the rest.
#[test]
fn the_strip_folds_into_the_menu() {
    let mut app = with_results();
    app.run(AppCommand::ReplaceGame(Some(Mode::Classic)));
    let mut shows = |width: u32| {
        app.resize(width, 400);
        app.settle();
        let [score, best, length] =
            ["Score, 0", "Best, 1,480", "Length, 4"].map(|label| app.has(Role::Group, label));
        let name = app.has(Role::Label, "Classic · Normal · Walls");
        assert!(app.has(Role::PopupButton, "Game"), "the menu is there at {width}");
        [score, best, length, name, app.has(Role::Button, "Pause")]
    };
    assert_eq!(shows(760), [true, true, true, true, true]);
    assert_eq!(shows(520), [true, true, true, false, true]);
    assert_eq!(shows(430), [true, true, false, false, true]);
    assert_eq!(shows(330), [true, false, false, false, false]);
}

#[test]
fn the_menu_holds_every_command_with_its_key() {
    let mut app = with_results();
    app.resize(620, 600);
    app.run(AppCommand::ReplaceGame(Some(Mode::Classic)));
    app.click(Role::PopupButton, "Game");
    app.settle();
    app.snapshot("menu");
}
/// In full screen the garden has the whole window, with the strip over it,
/// and the strip works as it does in a window.
#[test]
fn in_full_screen_the_strip_stands_over_the_hedge() {
    let mut app = with_results();
    app.run(AppCommand::ReplaceGame(Some(Mode::Classic)));
    app.resize(1280, 760);
    app.settle();
    let framed = app.find_id("garden").place().expect("it shows");
    app.press("F11");
    app.settle();
    let whole = app.find_id("garden").place().expect("it shows");
    assert!(framed[1] > 0 && whole[1] == 0, "{framed:?} {whole:?}");
    app.snapshot_in("full-screen", Variants::SCHEMES);
    app.check_accessibility();
    app.right_click_at((500.0, 20.0));
    app.settle();
    app.expect(Role::MenuItem, "Pause");
}
