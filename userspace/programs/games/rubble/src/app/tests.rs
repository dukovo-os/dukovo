// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it: its pages as they look, a game by the
//! keys and the pointer ([`play`]), what is kept and the walls' files
//! ([`files`]), the builder ([`builder`]), and what an AI client can do
//! ([`clients`]).

mod builder;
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
use super::shelf::ShelfCommand;
use super::window::AppCommand;
use super::{previews, rubble, samples};
use crate::kept::Results;
use crate::preferences::{Mode, PreferencesCommand};

/// How the game stands, as the app's own query says it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Standing {
    page: String,
    game: Option<String>,
    wall: Option<String>,
    score: u32,
    paused: bool,
    helped: bool,
    says: Vec<String>,
}

fn status(app: &mut TestApp) -> Standing {
    app.query_id("rubble.status", json!({})).expect("the window answers")
}

/// The app on its home page, in a window as large as the design's, on the day
/// its pictures show.
fn app() -> TestApp {
    at_home(TestApp::new(rubble()))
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
    let app = TestApp::new(rubble());
    stored::write(&app.data_folder(), results).expect("they are written");
    at_evening(app)
}

/// The app with a new game whose ball flies.
fn flying() -> TestApp {
    let mut app = app();
    app.press("Enter");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused, "the ball flies: {:?}", status(&mut app));
    app
}

/// The app with results, walls, and the page that `mode` shows.
fn with_walls(mode: Mode) -> TestApp {
    let mut app = with_book(&samples::results());
    for (id, wall) in samples::walls() {
        app.run(ShelfCommand::Put { id, wall: Some(Arc::new(wall)) });
    }
    app.run(PreferencesCommand::Mode(mode));
    app.run(PreferencesCommand::Level(8));
    app.settle();
    app
}

/// Every page and state, by its preview.
#[test]
fn every_page_and_state() {
    type State = (&'static str, fn() -> App, (u32, u32));
    let states: [State; 19] = [
        ("home-going-on", previews::home_going_on, (924, 578)),
        ("walls", previews::walls, (924, 578)),
        ("no-walls", previews::no_walls, (924, 578)),
        ("paused", previews::paused, (924, 620)),
        ("ended", previews::ended, (924, 620)),
        ("cleared", previews::cleared, (924, 620)),
        ("first-start", previews::first_start, (480, 400)),
        ("help-offer", previews::help_offer, (480, 400)),
        ("earlier", previews::earlier, (480, 460)),
        ("trouble", previews::trouble, (700, 460)),
        ("elsewhere", previews::elsewhere, (480, 400)),
        ("damaged", previews::damaged, (480, 400)),
        ("question", previews::question, (924, 578)),
        ("statistics", previews::statistics, (760, 520)),
        ("statistics-journey", previews::statistics_of_the_journey, (760, 520)),
        ("preferences-playing", previews::preferences_for_playing, (640, 480)),
        ("preferences-keys", previews::preferences_for_keys, (640, 480)),
        ("preferences-help", previews::preferences_for_help, (640, 480)),
        ("how-to-play", previews::how_to_play, (420, 480)),
    ];
    for (name, make, (width, height)) in states {
        let mut app = at_evening(TestApp::new(make()));
        app.resize(width, height);
        app.settle();
        app.snapshot(name);
        app.check_accessibility();
    }
}

/// The pages a person is on most, in all the colors.
#[test]
fn home_the_field_and_the_builder_in_every_scheme() {
    type Page = (&'static str, fn() -> App);
    let pages: [Page; 3] =
        [("home", previews::home), ("field", previews::play), ("builder", previews::builder)];
    for (name, make) in pages {
        let mut app = at_evening(TestApp::new(make()));
        app.snapshot_in(name, Variants::SCHEMES);
        app.check_accessibility();
    }
}

#[test]
fn a_narrow_window_large_words_and_words_from_the_right() {
    let mut app = at_evening(TestApp::new(previews::home()));
    app.resize(424, 600);
    app.snapshot("home-narrow");
    app.resize(924, 578);
    app.snapshot_in("home", Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
}

/// In full screen the place has the whole window, with the strip on it, and
/// the strip works as it does in a window.
#[test]
fn in_full_screen_the_strip_stands_on_the_place() {
    let mut app = at_evening(TestApp::new(previews::play()));
    app.resize(1280, 760);
    app.settle();
    let framed = app.find_id("field").place().expect("it shows");
    app.press("F11");
    app.settle();
    let whole = app.find_id("field").place().expect("it shows");
    assert!(framed[1] > 0 && whole[1] == 0, "{framed:?} {whole:?}");
    app.snapshot_in("full-screen", Variants::SCHEMES);
    app.check_accessibility();
    app.right_click_at((500.0, 20.0));
    app.settle();
    app.expect(Role::MenuItem, "Pause");
}

#[test]
fn a_paused_game_in_large_words() {
    let mut app = at_evening(TestApp::new(previews::paused()));
    app.resize(440, 656);
    app.settle();
    app.snapshot_in("paused", Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
}

/// The strip keeps what matters most as the window gets narrower, and the
/// menu has the rest.
#[test]
fn the_strip_folds_into_the_menu() {
    let mut app = at_evening(TestApp::new(previews::play()));
    let mut shows = |width: u32| {
        app.resize(width, 420);
        app.settle();
        assert!(app.has(Role::PopupButton, "Game"), "the menu is there at {width}");
        let name = app.has(Role::Label, "Level 8 · Keystone");
        let lives = ["1 life", "2 lives", "3 lives", "4 lives"];
        let lives = lives.iter().any(|lives| app.has(Role::Image, lives));
        [name, lives, app.has(Role::Button, "Pause")]
    };
    assert_eq!(shows(760), [true, true, true]);
    assert_eq!(shows(520), [false, true, true]);
    assert_eq!(shows(330), [false, true, false]);
}

#[test]
fn the_menu_holds_every_command_with_its_key() {
    let mut app = at_evening(TestApp::new(previews::paused()));
    app.resize(620, 600);
    app.click(Role::PopupButton, "Game");
    app.settle();
    app.snapshot("menu");
}
