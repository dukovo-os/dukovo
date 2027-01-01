// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kept files: the older version's counts, the results of games, and
//! files that a person edited.

use dukui::prelude::Date;
use dukui::stored;

use super::*;
use crate::rules::{Cells, Choice, Deal, Draw, Kind, Move, Passes};

const PYRAMID: Choice = Choice::Pyramid { passes: Passes::Three };

fn an_empty_folder() -> scratch::Scratch {
    scratch::Scratch::new()
}

/// A folder of the test's own, which goes with it.
mod scratch {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    pub(super) struct Scratch(PathBuf);

    impl Scratch {
        pub(super) fn new() -> Scratch {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("suits-kept-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).expect("the folder for tests can be written");
            Scratch(path)
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn ended(won: bool, moves: u32, played_ms: u64) -> Ended {
    Ended { choice: PYRAMID, number: 3, won, moves, played_ms, helped: false, day: None }
}

#[test]
fn the_older_versions_counts_are_read_once_and_only_what_is_sound() {
    let folder = an_empty_folder();
    let old = r#"{"stats":{
        "freecell-3":{"played":7,"won":9,"streak":2,"longest":1,"best_time":65,"fewest_moves":80},
        "klondike-draw3-none":{"played":0,"won":0},
        "clock":{"played":4,"won":1}},"more":[1,2]}"#;
    std::fs::write(folder.join("stats.json"), old).expect("it is written");
    let results = open(&folder).results;
    let three = Choice::FreeCell { cells: Cells::Three };
    let tally = results.tally(three).expect("the counts are there");
    assert_eq!((tally.played, tally.won), (7, 7), "no more are won than were played");
    assert_eq!((tally.fastest_ms, tally.fewest), (Some(65_000), Some(80)));
    assert_eq!(results.streak(Kind::FreeCell).best, 2, "the best run is no less than this one");
    assert_eq!(results.counts(Kind::Klondike), (0, 0));

    // Once there are results of this version, the old file is not read.
    let mut own = Results::default();
    own.record(&ended(true, 30, 90_000));
    stored::write(&folder, &own).expect("it is written");
    let results = open(&folder).results;
    assert_eq!(results.counts(Kind::FreeCell), (0, 0));
    assert_eq!(results.counts(Kind::Pyramid), (1, 1));
}

#[test]
fn an_old_file_that_is_damaged_or_too_long_is_as_if_there_were_none() {
    for old in ["{".to_owned(), format!("{{\"stats\":{{}},\"x\":\"{}\"}}", "y".repeat(70_000))] {
        let folder = an_empty_folder();
        std::fs::write(folder.join("stats.json"), old).expect("it is written");
        let opened = open(&folder);
        assert_eq!(opened.results, Results::default());
        assert!(opened.folder.set_aside().is_empty(), "the other version's file is let be");
    }
}

#[test]
fn results_count_wins_runs_and_the_best_but_no_helped_game() {
    let mut results = Results::default();
    results.record(&ended(true, 40, 90_000));
    let better = results.record(&ended(true, 38, 95_000));
    assert!(better.is_shortest && !better.is_fastest);
    results.record(&Ended { helped: true, ..ended(true, 2, 1_000) });
    results.record(&ended(false, 12, 5_000));
    let tally = results.tally(PYRAMID).expect("the counts are there");
    assert_eq!((tally.played, tally.won), (3, 2));
    assert_eq!((tally.fastest_ms, tally.fewest), (Some(90_000), Some(38)));
    let streak = results.streak(Kind::Pyramid);
    assert_eq!((streak.now, streak.best), (0, 2));
    assert_eq!(results.helped(Kind::Pyramid), 1);
    assert_eq!(results.last(Kind::Pyramid).collect::<Vec<_>>(), [false, true, true]);
}

#[test]
fn a_day_that_was_won_stays_won() {
    let day = Date::new(2026, 12, 25);
    let mut results = Results::default();
    results.record(&Ended { day, ..ended(true, 40, 90_000) });
    results.record(&Ended { day, ..ended(false, 4, 9_000) });
    assert!(results.day(day.expect("a day")).is_some_and(|day| day.won));
}

#[test]
fn games_under_way_are_read_again_and_a_file_that_was_edited_is_put_aside() {
    let game = |choice, number| Game::new(Deal { choice, number }, None).expect("a deal");
    let mut pyramid = game(PYRAMID, 3);
    pyramid.history.play(Move::Stock).expect("a turn");
    let klondike = Choice::Klondike { draw: Draw::One, winnable: false, points: true };
    let good = UnderWay { games: vec![pyramid.clone(), game(klondike, 6)] };
    let folder = an_empty_folder();
    stored::write(&folder, &good).expect("it is written");
    assert_eq!(open(&folder).under_way, good);

    let folder = an_empty_folder();
    // The same game twice, as no program writes it.
    stored::write(&folder, &UnderWay { games: vec![pyramid] }).expect("it is written");
    let file = folder.join("under-way.toml");
    let text = std::fs::read_to_string(&file).expect("it is there");
    let at = text.find("[[games]]").expect("the game is there");
    std::fs::write(&file, format!("{text}\n{}", &text[at..])).expect("it is written");
    let opened = open(&folder);
    assert!(opened.under_way.games.is_empty());
    assert!(opened.folder.set_aside()[0].holds::<UnderWay>());
}
