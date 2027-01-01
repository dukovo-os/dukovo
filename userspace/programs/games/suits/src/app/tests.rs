// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it: its pages as they look, the games by
//! keys, by pointer and by commands ([`play`]), what is kept ([`files`]),
//! and what an AI client can do ([`clients`]).

mod clients;
mod files;
mod play;

use std::sync::Arc;
use std::time::Duration;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::stored;
use dukui::style::Scheme;
use dukui::testing::{Direction, TestApp, Variants};
use serde_json::json;

use super::book::BookCommand;
use super::played::Played;
use super::window::{AppCommand, MoveSaid, Standing, TableSaid};
use super::{previews, samples, suits};
use crate::kept::Game;
use crate::kept::Results;
use crate::preferences::PreferencesCommand;

/// Every scheme: the usual one and high contrast as pictures, and the light
/// one, which differs little, as a checksum.
const SCHEMES: Variants = Variants::DEFAULT
    .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
    .union(Variants::SCHEMES.as_checksums());
/// Words that go from the right.
const FROM_RIGHT: Variants = Variants::one(Scheme::Dark, 100, Direction::RightToLeft);
/// Words of twice the size.
const LARGE: Variants = Variants::one(Scheme::Dark, 200, Direction::LeftToRight);

/// A part of a window, by its role and its name.
type Part = (Role, &'static str);

/// What stands over the page, where `title` is its title.
const fn plate(title: &'static str) -> Option<Part> {
    Some((Role::Group, title))
}

/// The question that hangs from the title bar.
const fn question(title: &'static str) -> Option<Part> {
    Some((Role::AlertDialog, title))
}

/// The plate of the choices, which is the first of the home page and has no
/// name.
const CHOICES: Option<Part> = Some((Role::Group, ""));

/// Compares the window with its picture. Where only a `part` of it is new, the
/// picture is of that part, and the whole window is compared by a checksum.
fn compare(app: &mut TestApp, name: &str, part: Option<Part>, variants: Variants) {
    let Some((role, title)) = part else { return app.snapshot_in(name, variants) };
    app.snapshot_in(name, variants.as_checksums());
    app.find_nth(role, title, 0).snapshot_in(&format!("{name}-part"), variants);
}

/// What a client hears of how the window stands.
fn status(app: &mut TestApp) -> Standing {
    app.query_id("suits.status", json!({})).expect("the window answers")
}

/// The app in a window as large as the design's, on the day its pictures
/// show.
fn app() -> TestApp {
    at_evening(TestApp::new(suits()))
}

/// A game of Klondike that was played for over a minute.
fn long_game() -> Arc<Game> {
    let game = samples::played(samples::KLONDIKE, 6, 58);
    assert!(game.played_ms > 60_000, "{} ms", game.played_ms);
    Arc::new(game)
}

/// `app` on the design's evening, once its files are read.
fn at_evening(mut app: TestApp) -> TestApp {
    app.set_now(samples::december(25).at(Time::new(21, 41)));
    app.resize(944, 600);
    app.settle();
    app
}

/// The app where these `results` are kept.
fn with_book(results: &Results) -> TestApp {
    let app = TestApp::new(suits());
    stored::write(&app.data_folder(), results).expect("they are written");
    at_evening(app)
}

#[test]
fn home_shows_the_five_their_choices_and_the_deck() {
    let mut app = at_evening(TestApp::new(previews::home()));
    app.snapshot_in("home", SCHEMES);
}

#[test]
fn a_table_has_its_strip_and_its_cards() {
    let mut app = at_evening(TestApp::new(previews::klondike()));
    app.resize(854, 654);
    app.settle();
    app.snapshot_in("klondike", SCHEMES);
}

/// Every other page and state, by its preview. The home page and the table
/// of Klondike have all the colors, so the other schemes are theirs.
#[test]
fn every_page_and_state() {
    type State = (&'static str, fn() -> App, (u32, u32), Option<Part>);
    let states: [State; 15] = [
        ("spider", previews::spider, (854, 560), None),
        ("free-cell", previews::free_cell, (854, 560), None),
        ("tri-peaks", previews::tri_peaks, (854, 560), None),
        ("pyramid", previews::pyramid, (854, 560), None),
        ("helped", previews::helped, (854, 654), Some((Role::Label, "Played with help"))),
        ("lost", previews::lost, (854, 654), plate("There is no way to win from here")),
        ("won", previews::won, (854, 654), plate("Your fastest win")),
        ("hint", previews::hint, (480, 400), None),
        ("damaged", previews::damaged, (480, 400), plate("Your statistics could not be read")),
        ("question", previews::question, (944, 600), question("Leave the game under way?")),
        ("home-free-cell", previews::home_for_free_cell, (944, 600), CHOICES),
        ("statistics", previews::statistics, (760, 520), None),
        ("days", previews::days, (440, 520), None),
        ("preferences", previews::preferences, (500, 420), None),
        ("how-to-play", previews::how_to_play, (440, 480), None),
    ];
    for (name, make, (width, height), part) in states {
        let mut app = at_evening(TestApp::new(make()));
        app.resize(width, height);
        app.settle();
        compare(&mut app, name, part, Variants::DEFAULT);
        app.check_accessibility();
    }
}

#[test]
fn a_narrow_home_and_one_whose_words_go_from_the_right() {
    let mut app = at_evening(TestApp::new(previews::home()));
    app.snapshot_in("home", FROM_RIGHT.as_checksums());
    app.resize(360, 900);
    app.settle();
    app.snapshot("home-narrow");
}

/// The cards keep their places where words go from the right, and grow with
/// the words.
#[test]
fn a_table_in_other_sizes_and_languages() {
    let mut app = at_evening(TestApp::new(previews::klondike()));
    app.snapshot_in("klondike-wide", FROM_RIGHT.as_checksums());
    app.resize(1180, 760);
    app.snapshot_in("klondike-wide", LARGE.as_checksums());
    app.resize(360, 480);
    app.settle();
    app.snapshot("klondike-narrow");
}
