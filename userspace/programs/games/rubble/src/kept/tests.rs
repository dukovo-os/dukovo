// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the results hold, and what of all that is kept comes back from the
//! disk, each rule in a folder of its own.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use dukui::stored::write;
use dukui::time::Date;

use super::*;
use crate::rules::seen::Seen;
use crate::rules::{Choice, Ending, Game, Help, Speed, Status};
use crate::walls::{WallError, Wrong};

/// A folder that goes when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("rubble-kept-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    fn put(&self, name: &str, text: &[u8]) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // What a test leaves in the temporary folder is no failure of it.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn day(number: u8) -> Date {
    Date::new(2026, 12, number).expect("a day")
}

const JOURNEY: Choice = Choice::Journey { level: 1, speed: Speed::Normal };

fn new_game() -> Game {
    Game::new(JOURNEY, Help::default(), 1).expect("a game")
}

/// A journey that ended in `level` with `score`.
fn ended(level: u8, score: u32) -> Seen {
    let mut seen = new_game().seen();
    (seen.level, seen.score, seen.score_here) = (Some(level), score, score);
    (seen.broken, seen.played_ms) = (score / 10, 1_000);
    seen.status = Status::Over(Ending::NoLives);
    seen
}

fn points(results: &Results) -> Vec<u32> {
    results.journey_at(Speed::Normal).map(|best| best.points).collect()
}

#[test]
fn a_best_list_holds_ten_and_says_the_best_before() {
    let mut results = Results::default();
    let first = results.record(&ended(1, 50), &JOURNEY, None, day(1));
    assert_eq!(first, Recorded { before: 0, best: true });
    for score in 1..=12 {
        results.record(&ended(1, score * 100), &JOURNEY, None, day(2));
    }
    assert_eq!(points(&results), (3..=12).rev().map(|one| one * 100).collect::<Vec<_>>());
    let small = results.record(&ended(1, 20), &JOURNEY, None, day(3));
    assert_eq!(small, Recorded { before: 1200, best: false });
}

#[test]
fn a_game_with_help_is_counted_apart_and_never_is_a_best_one() {
    let mut results = Results::default();
    let mut seen = ended(5, 9000);
    seen.helped = true;
    assert!(!results.record(&seen, &JOURNEY, None, day(1)).best);
    assert!(points(&results).is_empty());
    assert_eq!((results.helped.games, results.unaided.games), (1, 0));
    assert_eq!(results.reached, 5, "a level reached stays open all the same");
}

#[test]
fn a_cleared_level_opens_the_next_and_keeps_its_best() {
    let mut results = Results::default();
    let mut seen = ended(3, 700);
    seen.largest_fall = 9;
    results.level_cleared(&seen);
    (seen.score_here, seen.largest_fall) = (400, 12);
    results.level_cleared(&seen);
    assert_eq!(results.level(3), Some(&Level { number: 3, points: 700, fall: 12 }));
    assert_eq!(results.reached, 4);
}

#[test]
fn all_that_is_kept_comes_back_as_it_was() {
    let scratch = Scratch::new();
    let mut results = Results::default();
    results.record(&ended(2, 880), &JOURNEY, None, day(4));
    results.made_by("gate", Some("Assistant".to_owned()));
    write(&scratch.0, &results).expect("it is written");
    let under_way = UnderWay::of(&new_game(), None);
    write(&scratch.0, &under_way).expect("it is written");
    let opened = open(&scratch.0, false);
    assert_eq!((opened.results, opened.under_way), (results, under_way));
}

#[test]
fn a_game_that_is_over_is_not_under_way() {
    let mut game = new_game();
    while !matches!(game.status(), Status::Over(_)) {
        let send = game.status() == Status::Waiting;
        let _ = game.step(crate::rules::Input { send, ..Default::default() }).count();
    }
    assert_eq!(UnderWay::of(&game, None), UnderWay::default());
}

#[test]
fn results_beyond_their_bounds_are_put_aside() {
    let scratch = Scratch::new();
    write(&scratch.0, &Results { reached: 3, ..Results::default() }).expect("it is written");
    let file = scratch.0.join("results.toml");
    let text = std::fs::read_to_string(&file).expect("it is there");
    std::fs::write(&file, text.replace("reached = 3", "reached = 200")).expect("it is written");
    let opened = open(&scratch.0, false);
    assert_eq!(opened.results, Results::default());
    assert_eq!(opened.folder.set_aside().len(), 1);
}

#[test]
fn the_earlier_versions_scores_are_read_once_and_a_wild_file_is_left() {
    let scratch = Scratch::new();
    let old = br#"{"relaxed":{"score":0,"level":0},"normal":{"score":14320,"level":9},
        "fast":{"score":500,"level":2}}"#;
    scratch.put("scores.json", old);
    let opened = open(&scratch.0, false);
    let one = Earlier { speed: Speed::Normal, points: 14_320, level: 9 };
    assert!(opened.results.earlier.contains(&one) && opened.results.tells_of_earlier);
    assert_eq!(opened.results.earlier.len(), 2);

    drop(opened);
    scratch.put("scores.json", b"{ \"normal\": 7 ");
    assert_eq!(open(&scratch.0, false).results, Results::default());
}

#[test]
fn the_shelf_reads_the_walls_and_names_what_is_none() {
    let scratch = Scratch::new();
    let good = "rubble 1\nname: Gate\nplace: Quarry\n\ncc..............\n";
    scratch.put("walls/gate.rubble", good.as_bytes());
    scratch.put("walls/other.rubble", b"hello");
    scratch.put("walls/large.rubble", &vec![b'c'; 100_000]);
    scratch.put("walls/notes.txt", b"no wall");
    scratch.put("walls/.hidden.rubble", good.as_bytes());
    let shelf = shelf::read(&scratch.0);
    assert_eq!(shelf.walls.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["gate"]);
    let names: Vec<_> = shelf.broken.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(names, ["large", "other"]);
    assert_eq!(shelf.broken[1].1, WallError { line: 1, what: Wrong::NotAWall });
}

#[test]
fn a_walls_file_is_written_whole_and_taken_away() {
    let scratch = Scratch::new();
    let text = "rubble 1\nname: Gate\nplace: Quarry\n\ncc..............\n";
    let wall = crate::walls::read(text.as_bytes()).expect("a wall");
    shelf::write(&scratch.0, "gate", &wall).expect("it is written");
    assert_eq!(shelf::read(&scratch.0).walls, [("gate".to_owned(), wall)]);
    shelf::remove(&scratch.0, "gate").expect("it goes");
    shelf::remove(&scratch.0, "gate").expect("one that is gone is no trouble");
    assert!(shelf::read(&scratch.0).walls.is_empty());
}

#[test]
fn an_id_names_a_file_in_the_folder_and_none_elsewhere() {
    for id in ["", "../gate", "a/b", ".gate", "a\0b", "a\\b", &"x".repeat(201)] {
        assert!(!shelf::is_id(id), "{id:?}");
    }
    let none = |_: &str| false;
    assert_eq!(shelf::id_for("My first castle", none), "my-first-castle");
    assert_eq!(shelf::id_for("../../etc", none), "etc");
    assert_eq!(shelf::id_for("🏰", none), "wall");
    assert_eq!(shelf::id_for("Gate", |id| id == "gate"), "gate-2");
    let long = shelf::id_for(&"ß".repeat(400), none);
    assert!(shelf::is_id(&long), "{} bytes", long.len());
}

/// A name in lower case can have marks that its capitals had not.
#[test]
fn every_wall_gets_an_id_that_is_read_back() {
    for name in ["İstanbul", "ΑΣ", "Ǆungla", "क़िला", "１２３", "ﬁn"] {
        let id = shelf::id_for(name, |_| false);
        assert!(shelf::is_id(&id), "{name} is {id:?}");
    }
}

/// The largest there can be, with the longest names.
#[test]
fn results_with_every_wall_and_the_longest_names_can_be_written() {
    let scratch = Scratch::new();
    let mut results = Results::default();
    for number in 0..shelf::MOST {
        let id = shelf::id_for(&format!("{number} {}", "ß".repeat(200)), |_| false);
        let maker = dukui::text::safe_name(&"e\u{301}\u{302}\u{303}".repeat(100), 40);
        results.made_by(&id, maker);
    }
    let name = "👩🏽‍👩🏽‍👧🏽‍👦🏽".repeat(40);
    let wall = crate::walls::Wall::new(&name, crate::walls::Place::Quarry).expect("a name");
    let choice = Choice::Wall { wall: Box::new(wall), speed: Speed::Normal };
    for _ in 0..30 {
        results.record(&ended(1, 700), &choice, Some("1"), day(1));
        results.record(&ended(24, u32::MAX), &JOURNEY, None, day(1));
    }
    write(&scratch.0, &results).expect("it is written");
    assert_eq!(open(&scratch.0, false).results, results);
}
