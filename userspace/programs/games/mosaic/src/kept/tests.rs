// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What counts, what is kept in the folder and what a damaged one does.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use dukui::stored;
use dukui::time::Date;

use super::*;
use crate::preferences::BoardSize;
use crate::rules::seen::Seen;
use crate::rules::{Cell, Kind, Size, Status};

/// A folder of its own for a test, which goes with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name =
            format!("mosaic-kept-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("the folder for temporary files can be written");
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn december(day: u8) -> Date {
    Date::new(2026, 12, day).expect("the day is one there is")
}

/// A game as it is seen once it ended as `status` after `ms`.
fn ended(status: Status, ms: u64) -> Seen {
    let mut seen = Game::new(Size::Medium, Kind::NoGuess, 7, 0).seen();
    (seen.status, seen.played_ms) = (status, ms);
    seen
}

const LOST: Status = Status::Lost(Cell { x: 1, y: 1 });

#[test]
fn a_best_time_is_told_with_the_one_before() {
    let mut results = Results::default();
    let first = results.record(&ended(Status::Won, 130_000), december(2));
    assert_eq!(first, Recorded { before: None, best: true, new_picture: true });
    let slower = results.record(&ended(Status::Won, 140_000), december(3));
    assert_eq!(slower, Recorded { before: Some(130_000), best: false, new_picture: false });
    let faster = results.record(&ended(Status::Won, 112_000), december(14));
    assert_eq!(faster, Recorded { before: Some(130_000), best: true, new_picture: false });
    results.record(&ended(LOST, 5_000), december(15));
    let times: Vec<u32> =
        results.best(BoardSize::Medium, Kind::NoGuess).iter().map(|best| best.ms).collect();
    assert_eq!(times, [112_000, 130_000, 140_000]);
    assert_eq!(results.counts(BoardSize::Medium, Kind::NoGuess), Counts { played: 4, won: 3 });
}

#[test]
fn a_game_that_went_on_brings_its_picture_and_no_time() {
    let mut results = Results::default();
    results.record(&ended(LOST, 9_000), december(1));
    let mut seen = ended(Status::Won, 90_000);
    seen.went_on = true;
    let recorded = results.record(&seen, december(1));
    assert_eq!(recorded, Recorded { new_picture: true, ..Recorded::default() });
    assert_eq!(results.all(), Counts { played: 1, won: 0 });
    assert_eq!(results.last.len(), 1);
}

#[test]
fn a_board_started_again_brings_nothing() {
    let mut results = Results::default();
    let mut seen = ended(Status::Won, 90_000);
    seen.again = true;
    assert_eq!(results.record(&seen, december(1)), Recorded::default());
    assert_eq!(results, Results::default());
}

/// The month shows the day as cleared, with no time and no picture.
#[test]
fn a_days_board_started_again_clears_the_day_alone() {
    let mut results = Results::default();
    let day = december(20);
    let seen = Seen { again: true, day: Some(day), ..ended(Status::Won, 50_000) };
    assert_eq!(results.record(&seen, december(21)), Recorded::default());
    let cleared = Results { days: vec![Day { day, ms: None }], ..Results::default() };
    assert_eq!(results, cleared);
}

#[test]
fn a_game_with_help_is_counted_apart_and_brings_its_picture() {
    let mut results = Results::default();
    let mut seen = ended(Status::Won, 90_000);
    seen.helped = true;
    assert!(results.record(&seen, december(1)).new_picture);
    assert_eq!(results.helped, Counts { played: 1, won: 1 });
    assert_eq!(results.all(), Counts::default());
    assert!(results.best(BoardSize::Medium, Kind::NoGuess).is_empty());
    assert!(results.last[0].helped);
}

#[test]
fn a_size_of_ones_own_keeps_a_count_only() {
    let mut results = Results::default();
    let size = Size::Custom { columns: 10, rows: 10, mines: 12 };
    let seen = Seen { size, ..ended(Status::Won, 90_000) };
    results.record(&seen, december(1));
    assert_eq!(results.yours, Counts { played: 1, won: 1 });
    assert!(results.lists.is_empty());
}

#[test]
fn a_day_keeps_its_best_time_and_frames_its_picture_in_gold() {
    let mut results = Results::default();
    let day = Some(december(20));
    results.record(&Seen { helped: true, day, ..ended(Status::Won, 50_000) }, december(21));
    assert_eq!(results.day(december(20)), Some(&Day { day: december(20), ms: None }));
    results.record(&Seen { day, ..ended(Status::Won, 80_000) }, december(21));
    results.record(&Seen { day, ..ended(Status::Won, 90_000) }, december(21));
    assert_eq!(results.days, [Day { day: december(20), ms: Some(80_000) }]);
    assert_eq!(results.pictures.len(), 1);
    assert!(results.pictures[0].gold);
}

#[test]
fn only_so_much_is_kept() {
    let mut results = Results::default();
    for at in 0..100 {
        let day = december(1).plus_days(at);
        results.record(&Seen { day: Some(day), ..ended(Status::Won, 60_000) }, day);
    }
    assert_eq!((results.days.len(), results.last.len()), (60, 20));
    assert_eq!(results.best(BoardSize::Medium, Kind::NoGuess).len(), 10);
    assert_eq!(results.all().won, 100);
}

/// The results in `folder` as a window reads them.
fn opened(folder: &Scratch) -> Opened {
    open(&folder.0, false)
}

#[test]
fn what_was_written_is_read() {
    let folder = Scratch::new();
    let mut results = Results::default();
    results.record(&ended(Status::Won, 60_000), december(1));
    results.record(&Seen { day: Some(december(2)), ..ended(Status::Won, 70_000) }, december(2));
    stored::write(&folder.0, &results).expect("it is written");
    let game = Game::today(december(3), 0);
    stored::write(&folder.0, &UnderWay::of(&game)).expect("it is written");
    let opened = opened(&folder);
    assert!(opened.folder.is_here() && opened.folder.set_aside().is_empty());
    assert_eq!(opened.folder.refused(), None);
    assert_eq!(opened.results, results);
    assert_eq!(opened.under_way, Some(game));
}

/// Somebody may have edited the file. DukUI writes no such results.
#[test]
fn results_that_no_game_brings_are_put_aside() {
    let mut results = Results::default();
    results.record(&Seen { picture: 5, ..ended(Status::Won, 60_000) }, december(1));
    for (from, to) in [("won = 1", "won = 2"), ("picture = 5", "picture = 24")] {
        let folder = Scratch::new();
        stored::write(&folder.0, &results).expect("it is written");
        let path = folder.0.join("results.toml");
        let text = fs::read_to_string(&path).expect("it is there");
        assert!(text.contains(from), "{text}");
        fs::write(&path, text.replacen(from, to, 1)).expect("it is written");
        let opened = opened(&folder);
        assert_eq!(opened.folder.set_aside().len(), 1, "{to}");
        assert_eq!(opened.results, Results::default());
    }
}

#[test]
fn a_damaged_board_is_put_aside_and_the_results_stay() {
    let folder = Scratch::new();
    let mut results = Results::default();
    results.record(&ended(Status::Won, 60_000), december(1));
    stored::write(&folder.0, &results).expect("it is written");
    fs::write(folder.0.join("under-way.toml"), "game = 3").expect("it is written");
    let opened = opened(&folder);
    assert_eq!(opened.results, results);
    assert_eq!(opened.under_way, None);
    let aside = opened.folder.set_aside();
    assert!(aside.len() == 1 && aside[0].holds::<UnderWay>() && !aside[0].yesterday);
}

#[test]
fn the_times_of_the_version_before_count_on() {
    let folder = Scratch::new();
    let old = r#"{
        "medium_no_guess": {
            "best": [{"tenths": 1200, "day": 20000}, {"tenths": 1100, "day": 20001}],
            "won": 2, "played": 5
        },
        "small_classic": {"best": [], "won": 0, "played": 3},
        "large_classic": {"best": [{"tenths": 3000, "day": 4000000000}], "won": 1, "played": 1},
        "last": {"size": "medium"}
    }"#;
    fs::write(folder.0.join("scores.json"), old).expect("it is written");
    let results = opened(&folder).results;
    let medium = results.best(BoardSize::Medium, Kind::NoGuess);
    assert_eq!(medium.iter().map(|best| best.ms).collect::<Vec<_>>(), [110_000, 120_000]);
    assert_eq!(medium[1].day, Date::new(2024, 10, 4).expect("the day is one there is"));
    assert_eq!(results.counts(BoardSize::Small, Kind::Any), Counts { played: 3, won: 0 });
    assert!(results.best(BoardSize::Large, Kind::Any).is_empty(), "nobody played on that day");
    assert!(results.is_sound());
    assert!(folder.0.join("scores.json").exists(), "the version before finds it again");
}

#[test]
fn an_old_file_that_cannot_be_read_changes_nothing() {
    for text in ["", "[]", "{\"small_classic\": 3}", &"x".repeat(100_000)] {
        let folder = Scratch::new();
        fs::write(folder.0.join("scores.json"), text).expect("it is written");
        assert_eq!(opened(&folder).results, Results::default());
    }
}

#[test]
fn boards_of_every_size_are_kept_and_go_on() {
    let own = Size::Custom { columns: 40, rows: 24, mines: 240 };
    for size in [Size::Small, Size::Medium, Size::Large, own] {
        for kind in [Kind::NoGuess, Kind::Any] {
            let folder = Scratch::new();
            let mut game = Game::new(size, kind, 11, 0);
            game.open(Cell { x: 4, y: 4 });
            game.add_time(1_234);
            game.flag(Cell { x: 0, y: 0 });
            stored::write(&folder.0, &UnderWay::of(&game)).expect("it is written");
            let length = fs::metadata(folder.0.join("under-way.toml")).map_or(0, |it| it.len());
            assert!(length < 1 << 18, "{size:?} takes {length} bytes");
            assert_eq!(UnderWay::read(&folder.0), Some(game));
        }
    }
}
