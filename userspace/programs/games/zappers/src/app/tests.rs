// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it: its pages as they look, a game by the
//! keys ([`play`]), the sky of figures ([`sky`]), what is kept and the other
//! window beside it ([`files`]), and what an AI client can do ([`clients`]).

mod clients;
mod files;
mod play;
mod sky;

use std::time::Duration;

use dukui::prelude::*;
use dukui::stored;
use dukui::style::Scheme;
use dukui::testing::{Direction, Role, TestApp, Variants, json};
use dukui::widget::KeyCode;

use super::book::BookCommand;
use super::window::{AppCommand, Start};
use super::{previews, samples, zappers};
use crate::kept::Results;
use crate::preferences::PreferencesCommand;
use crate::rules::Game;

/// How the game stands, as the app's own query says it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Standing {
    page: String,
    game: Option<String>,
    stage: Option<String>,
    score: u32,
    ships: u8,
    paused: bool,
    helped: bool,
    says: Option<String>,
}

fn status(app: &mut TestApp) -> Standing {
    app.query_id("zappers.status", json!({})).expect("the window answers")
}

/// The app on its home page, in a window as large as the design's, on the day
/// its pictures show.
fn app() -> TestApp {
    at_home(TestApp::new(zappers()))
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
    let app = TestApp::new(zappers());
    stored::write(&app.data_folder(), results).expect("they are written");
    at_evening(app)
}

/// The app with a new game whose first stage's card is gone.
fn flying() -> TestApp {
    let mut app = app();
    app.press("Enter");
    app.advance(Duration::from_millis(2_300));
    assert!(!status(&mut app).paused, "the game goes on");
    app
}

/// The app with some results and a game of more than a minute under way.
fn with_results() -> TestApp {
    let mut app = with_book(&samples::results());
    app.run(BookCommand::Keep(samples::long_game()));
    app.settle();
    app
}

#[test]
fn home_shows_the_sky_the_speed_and_the_best() {
    let mut app = with_results();
    app.snapshot_in("home", Variants::SCHEMES);
}

#[test]
fn the_field_has_its_strip_and_its_sides() {
    let mut app = at_evening(TestApp::new(previews::play()));
    app.snapshot_in("field", Variants::SCHEMES);
    app.resize(616, 630);
    app.settle();
    app.snapshot("field-folded");
}

/// Every other page and state, by its preview. The home page and the field
/// have all the colors, so the other schemes are theirs.
#[test]
fn every_page_and_state() {
    type State = (&'static str, fn() -> App, (u32, u32));
    let states: [State; 23] = [
        ("home-first", previews::home_at_first, (924, 578)),
        ("home-whole-sky", previews::home_with_the_whole_sky, (924, 578)),
        ("lantern", previews::lantern, (616, 630)),
        ("loom", previews::loom, (616, 630)),
        ("orrery", previews::orrery, (616, 630)),
        ("zenith", previews::zenith, (616, 630)),
        ("paused", previews::paused, (760, 560)),
        ("cleared", previews::cleared, (760, 560)),
        ("cleared-alone", previews::cleared_alone, (760, 560)),
        ("ended", previews::ended, (760, 560)),
        ("first-start", previews::first_start, (480, 400)),
        ("help-offer", previews::help_offer, (480, 400)),
        ("elsewhere", previews::elsewhere, (480, 400)),
        ("slow", previews::slow, (616, 630)),
        ("damaged", previews::damaged, (480, 400)),
        ("question", previews::question, (924, 578)),
        ("statistics", previews::statistics, (760, 520)),
        ("statistics-stages", previews::statistics_of_the_stages, (760, 520)),
        ("statistics-sky", previews::statistics_of_the_sky, (760, 520)),
        ("preferences-playing", previews::preferences_for_playing, (640, 520)),
        ("preferences-keys", previews::preferences_for_keys, (640, 520)),
        ("preferences-help", previews::preferences_for_help, (640, 520)),
        ("how-to-play", previews::how_to_play, (520, 326)),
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
    let right_to_left = Variants::one(Scheme::Dark, 100, Direction::RightToLeft);
    app.snapshot_in("home", right_to_left);
    app.snapshot_in("home", Variants::one(Scheme::Dark, 200, Direction::LeftToRight));

    drop(app);
    let mut app = at_evening(TestApp::new(previews::play()));
    app.snapshot_in("field", right_to_left);
    app.snapshot_in("field", Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    app.resize(330, 360);
    app.settle();
    app.snapshot("field-narrow");
    drop(app);
    let mut app = at_evening(TestApp::new(previews::paused()));
    app.resize(760, 640);
    app.settle();
    app.snapshot_in("paused", Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
}

/// The strip keeps what matters most as the window gets narrower, and the
/// menu has the rest.
#[test]
fn the_strip_folds_into_the_menu() {
    let mut app = with_results();
    app.run(AppCommand::GoOn);
    app.settle();
    let stands = status(&mut app);
    let score = format!("Score, {}", format::in_words(&format::number(stands.score)));
    let ships =
        if stands.ships == 1 { "1 ship".to_owned() } else { format!("{} ships", stands.ships) };
    let mut shows = |width: u32| {
        app.resize(width, 900);
        app.settle();
        let [score, best] = [score.as_str(), "Best, 42,180"].map(|name| app.has(Role::Group, name));
        assert!(app.has(Role::PopupButton, "Game"), "the menu is there at {width}");
        assert!(score, "the score is there at {width}");
        [
            best,
            app.has(Role::Label, "Stage 12 · Chevron"),
            app.has(Role::Group, &ships),
            app.has(Role::Button, "Pause"),
            app.has(Role::Label, "0 of 16 stars lit"),
        ]
    };
    assert_eq!(shows(924), [true, false, true, true, true]);
    assert_eq!(shows(848), [true, true, true, true, false]);
    assert_eq!(shows(740), [false, true, true, true, false]);
    assert_eq!(shows(530), [false, false, true, true, false]);
    assert_eq!(shows(330), [false, false, false, false, false]);
}

#[test]
fn the_menu_holds_every_command_with_its_key() {
    let mut app = with_results();
    app.resize(620, 600);
    app.run(AppCommand::GoOn);
    app.settle();
    app.click(Role::PopupButton, "Game");
    app.settle();
    app.snapshot("menu");
}
/// In full screen the sky has the whole window, with the strip on it, and
/// the strip works as it does in a window.
#[test]
fn in_full_screen_the_strip_stands_on_the_sky() {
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
    // Its place is over what covers a paused field too.
    app.run(AppCommand::Pause);
    app.settle();
    app.right_click_at((500.0, 20.0));
    app.settle();
    app.expect(Role::MenuItem, "Pause");
}
