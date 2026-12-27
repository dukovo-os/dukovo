// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it: its pages as they look, a board by the
//! pointer and the keys ([`play`]), what is kept ([`files`]), and what an AI
//! client can do ([`clients`]).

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
use super::{mosaic, previews, samples, words};
use crate::kept::Results;
use crate::preferences::{BoardSize, Effects, PreferencesCommand};
use crate::rules::{Cell, Game, Grid, Size};
use crate::solver::{Budget, Known, View, prove};

/// How the board stands, as the app's own query says it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Standing {
    page: String,
    game: Option<String>,
    mines_left: i32,
    seconds: u64,
    paused: bool,
    helped: bool,
    says: Vec<String>,
}

/// The board as the app's own query tells it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
struct Table {
    rows: Vec<String>,
    mines_left: i32,
    status: String,
}

impl Table {
    /// How many tiles show `letter`.
    fn count(&self, letter: char) -> usize {
        self.rows.iter().flat_map(|row| row.chars()).filter(|&it| it == letter).count()
    }

    /// What the tile at `cell` shows.
    fn at(&self, cell: Cell) -> char {
        char::from(self.rows[usize::from(cell.y)].as_bytes()[usize::from(cell.x)])
    }

    /// What somebody who reads the rows knows of a board of `mines`.
    fn known(&self, mines: u16) -> View {
        let grid = Grid { columns: self.rows[0].len() as u8, rows: self.rows.len() as u8 };
        let tiles = self.rows.iter().flat_map(|row| row.chars());
        let tiles = tiles.map(|it| match it.to_digit(10) {
            Some(number) => Known::Open(number as u8),
            None => Known::Closed,
        });
        View { grid, mines, tiles: tiles.collect() }
    }

    /// The tiles of a board of `mines` that are certainly safe.
    fn safe(&self, mines: u16) -> Vec<Cell> {
        let going = std::sync::atomic::AtomicBool::new(false);
        let proofs = prove(&self.known(mines), &mut Budget::new(u64::MAX, &going));
        proofs.iter().filter(|proof| !proof.mine).map(|proof| proof.cell).collect()
    }
}

/// The results as the app wrote them.
fn results(app: &TestApp) -> Results {
    let found = dukui::stored::read::<Results>(&app.data_folder());
    found.expect("the file can be read").value.expect("something was recorded")
}

fn status(app: &mut TestApp) -> Standing {
    app.query_id("mosaic.status", json!({})).expect("the window answers")
}

fn table(app: &mut TestApp) -> Table {
    let table: Option<Table> = app.query_id("mosaic.board", json!({})).expect("it answers");
    table.expect("a board is under way")
}

/// The app on its home page, in a window as large as the design's, on the day
/// its pictures show.
fn app() -> TestApp {
    at_home(TestApp::new(mosaic()))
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
    let app = TestApp::new(mosaic());
    stored::write(&app.data_folder(), results).expect("they are written");
    at_evening(app)
}

/// The app with `game` on the table.
fn with(game: Arc<Game>) -> TestApp {
    let mut app = app();
    app.run(BookCommand::Keep(game));
    app.run(AppCommand::GoOn);
    app.settle();
    assert_eq!(status(&mut app).page, "board");
    app
}

/// The app with a board of `size` that waits for its first press.
fn waiting(size: BoardSize) -> TestApp {
    let mut app = app();
    app.run(AppCommand::ReplaceGame(Some(size)));
    app.settle();
    app
}

/// The middle of the tile at `cell`, in the window's points.
fn place(app: &mut TestApp, cell: Cell) -> (f64, f64) {
    let name = format!("Row {}, column {},", cell.y + 1, cell.x + 1);
    let [left, top, width, height] =
        app.find_containing(Role::GridCell, &name).place().expect("the tile has a place");
    (f64::from(left) + f64::from(width) / 2.0, f64::from(top) + f64::from(height) / 2.0)
}

/// Presses and lets go the primary button on `cell`.
fn press(app: &mut TestApp, cell: Cell) {
    let at = place(app, cell);
    app.press_at(at);
    app.release_at(at);
    app.settle();
}

/// Opens what is certainly safe until the board is cleared.
fn clear(app: &mut TestApp, mines: u16) {
    while matches!(table(app).status.as_str(), "waiting" | "playing") {
        let safe = table(app).safe(mines);
        assert!(!safe.is_empty(), "a board without a guess always shows a safe tile");
        for cell in safe {
            if table(app).at(cell) == '#' {
                app.run(AppCommand::Press(super::play::Press::Open(cell)));
            }
        }
    }
}

/// Every page and state, by its preview.
#[test]
fn every_page_and_state() {
    type State = (&'static str, fn() -> App, (u32, u32));
    let states: [State; 23] = [
        ("home", previews::home, (924, 578)),
        ("home-own-size", previews::home_for_a_size_of_ones_own, (924, 578)),
        ("home-first", previews::first_home, (924, 578)),
        ("large", previews::large, (1024, 610)),
        ("small", previews::small, (284, 296)),
        ("won", previews::won, (684, 654)),
        ("lost", previews::lost, (884, 572)),
        ("unlucky", previews::unlucky, (334, 298)),
        ("paused", previews::paused, (314, 298)),
        ("first-start", previews::first_start, (480, 400)),
        ("helped", previews::helped, (380, 392)),
        ("elsewhere", previews::elsewhere, (480, 400)),
        ("damaged", previews::damaged, (480, 400)),
        ("question", previews::question, (924, 578)),
        ("statistics", previews::statistics, (760, 520)),
        ("best-times", previews::best_times, (760, 520)),
        ("pictures", previews::pictures, (334, 480)),
        ("picture", previews::picture, (560, 520)),
        ("preferences-playing", previews::preferences_for_playing, (640, 480)),
        ("preferences-look", previews::preferences_for_the_look, (640, 480)),
        ("preferences-keys", previews::preferences_for_keys, (640, 480)),
        ("how-to-play", previews::how_to_play, (420, 470)),
        ("days", previews::days, (440, 520)),
    ];
    for (name, make, (width, height)) in states {
        let mut app = at_evening(TestApp::new(make()));
        app.resize(width, height);
        app.settle();
        match name {
            "home" | "small" | "lost" | "won" => app.snapshot_in(name, Variants::SCHEMES),
            _ => app.snapshot(name),
        }
        app.check_accessibility();
    }
}

#[test]
fn the_time_played_in_all_is_said_in_hours_and_minutes() {
    let _app = TestApp::new(mosaic());
    for (minutes, said) in [(0, "0 min"), (45, "45 min"), (60, "1:00 h"), (425, "7:05 h")] {
        assert_eq!(words::said(&words::long_time(minutes * 60_000 + 59_999)), said);
    }
}

/// The picture of a win on its way from the last tile outward.
#[test]
fn a_picture_spreads_from_the_tile_opened_last() {
    let mut app = TestApp::new(previews::winning());
    app.set_now(samples::december(25).at(Time::new(21, 41)));
    app.resize(684, 654);
    app.snapshot("winning");
}

#[test]
fn a_narrow_window_large_words_and_words_from_the_right() {
    let shown = |make: fn() -> App, width: u32, height: u32| {
        let mut app = at_evening(TestApp::new(make()));
        app.resize(width, height);
        app.settle();
        app
    };
    shown(previews::home, 424, 600).snapshot("home-narrow");
    shown(previews::lost, 424, 600).snapshot("lost-narrow");
    let from_right = Variants::one(Scheme::Dark, 100, Direction::RightToLeft);
    let large = Variants::one(Scheme::Dark, 200, Direction::LeftToRight);
    for (name, make) in [("home", previews::home as fn() -> App), ("lost", previews::lost)] {
        shown(make, 884, 572).snapshot_in(name, from_right.union(large));
    }
}

/// The strip keeps what matters most as the window gets narrower, and the
/// menu has the rest.
#[test]
fn the_strip_folds_into_the_menu() {
    let mut app = waiting(BoardSize::Small);
    let mut shows = |width: u32| {
        app.resize(width, 400);
        app.settle();
        let mines = app.has(Role::Group, "Mines left, 10");
        let time = app.has(Role::Group, "Time, 0:00");
        let name = app.has(Role::Label, "Small · Never a guess");
        assert!(app.has(Role::PopupButton, "Game"), "the menu is there at {width}");
        [mines, time, name, app.has(Role::Button, "Pause")]
    };
    assert_eq!(shows(760), [true, true, true, true]);
    assert_eq!(shows(520), [true, true, false, true]);
    assert_eq!(shows(380), [true, true, false, false]);
    assert_eq!(shows(310), [true, false, false, false]);
}

#[test]
fn the_menu_holds_every_command_with_its_key() {
    let mut app = waiting(BoardSize::Small);
    app.resize(620, 600);
    app.click(Role::PopupButton, "Game");
    app.settle();
    app.snapshot("menu");
}
