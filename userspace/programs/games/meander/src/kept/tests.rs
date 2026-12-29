// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the results hold, and what of all that is kept comes back from the
//! disk, each rule in a folder of its own.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use dukui::stored::{Found, Turn, read, write};
use dukui::time::Date;

use super::*;
use crate::rules::seen::Seen;
use crate::rules::{BoardSize, Choice, Direction, Edges, Game, Help, Player, Speed};

/// A folder that goes when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("meander-kept-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    fn put(&self, name: &str, text: &[u8]) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn text(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.0.join(name)).ok()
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

const CLASSIC: Choice =
    Choice::Classic { size: BoardSize::Small, edges: Edges::Walls, speed: Speed::Normal };

fn new_game(choice: Choice) -> Game {
    Game::new(choice, Help::default(), 1).expect("a game")
}

/// A game that ended with `score`.
fn ended(score: u32) -> Seen {
    let mut seen = new_game(CLASSIC).seen();
    seen.score = score;
    seen.berries = score / 10;
    seen.played_ms = 1_000;
    seen
}

fn best_points(results: &Results) -> Vec<u32> {
    let best = results.classic_best(BoardSize::Small, Edges::Walls, Speed::Normal);
    best.iter().map(|best| best.points).collect()
}

#[test]
fn a_best_list_holds_ten_and_says_the_place_and_the_best_before() {
    let mut results = Results::default();
    let first = results.record(&ended(50), CLASSIC, day(1));
    assert_eq!(first, Recorded { before: 0, best: true, place: Some(1) });
    for score in [80, 20, 80] {
        results.record(&ended(score), CLASSIC, day(1));
    }
    let third = results.record(&ended(70), CLASSIC, day(1));
    assert_eq!(third, Recorded { before: 80, best: false, place: Some(3) });
    for score in 100..110 {
        results.record(&ended(score), CLASSIC, day(1));
    }
    assert_eq!(best_points(&results), (100..110).rev().collect::<Vec<_>>());
    assert_eq!(results.record(&ended(1), CLASSIC, day(1)).place, None);
    assert_eq!(results.last.len(), 16);
    for _ in 0..10 {
        results.record(&ended(0), CLASSIC, day(2));
    }
    assert_eq!((results.last.len(), results.last[0].day), (20, day(2)));
}

#[test]
fn a_game_with_help_is_counted_apart_and_enters_no_best_list() {
    let mut results = Results::default();
    let mut seen = ended(90);
    seen.helped = true;
    assert_eq!(results.record(&seen, CLASSIC, day(1)), Recorded::default());
    assert!(best_points(&results).is_empty());
    assert_eq!(results.best_with(CLASSIC, &seen), 0);
    assert_eq!(results.best_with(CLASSIC, &ended(90)), 90);
    assert_eq!((results.helped.games, results.helped.berries, results.unaided.games), (1, 9, 0));
    assert!(results.last[0].helped);
}

#[test]
fn a_game_for_two_is_not_kept() {
    let mut results = Results::default();
    results.record(&new_game(Choice::Two).seen(), Choice::Two, day(1));
    assert_eq!(results, Results::default());
}

#[test]
fn the_mazes_keep_their_best_the_highest_reached_and_those_cleared() {
    let choice = Choice::Maze { number: 2, speed: Speed::Fast };
    let mut seen = new_game(choice).seen();
    seen.score = 300;
    seen.maze = Some(crate::rules::seen::Maze { number: 4, tries: 0 });
    let mut results = Results::default();
    assert!(results.record(&seen, choice, day(1)).best);
    assert_eq!((results.reached, results.maze_best(Speed::Fast)), (4, 300));
    assert_eq!(results.cleared, [(2, false), (3, false)]);
    results.maze_cleared(4, true);
    results.maze_cleared(2, true);
    assert_eq!(results.reached, 5);
    assert_eq!(results.cleared, [(2, false), (3, false), (4, true)]);
    results.maze_cleared(4, false);
    assert_eq!(results.cleared[2], (4, false));
}

#[test]
fn a_day_keeps_its_first_game_and_the_best_after_it_for_sixty_days() {
    let mut results = Results::default();
    let choice = Choice::Today { day: day(1) };
    results.record(&ended(100), choice, day(1));
    assert!(!results.record(&ended(60), choice, day(1)).best);
    let better = results.record(&ended(140), choice, day(2));
    assert_eq!(better, Recorded { before: 100, best: true, place: None });
    let kept = *results.day(day(1)).expect("kept");
    assert_eq!((kept.first, kept.best), (100, Some(140)));
    results.record(&ended(10), Choice::Today { day: day(1).plus_days(59) }, day(1));
    assert!(results.day(day(1)).is_some());
    results.record(&ended(10), Choice::Today { day: day(1).plus_days(60) }, day(1));
    assert_eq!((results.day(day(1)), results.days.len()), (None, 2));
}

/// What the file of `text` under `name` reads as.
fn read_from<T: dukui::StoredFile>(name: &str, text: &str) -> Found<T> {
    let folder = Scratch::new();
    folder.put(name, text.as_bytes());
    read(&folder.0).unwrap()
}

#[test]
fn results_come_back_as_they_were() {
    let folder = Scratch::new();
    let mut results = Results::default();
    results.record(&ended(50), CLASSIC, day(1));
    let maze = Choice::Maze { number: 2, speed: Speed::Fast };
    results.record(&ended(70), maze, day(2));
    results.maze_cleared(2, true);
    results.record(&ended(60), Choice::Today { day: day(2) }, day(2));
    write(&folder.0, &results).unwrap();
    assert_eq!(open(&folder.0, Place::Window, false).results, results);
}

#[test]
fn results_that_no_game_brings_are_damaged() {
    let mut results = Results::default();
    results.maze_cleared(3, false);
    for number in [4, 5] {
        results.record(&ended(10), Choice::Today { day: day(number) }, day(number));
    }
    let folder = Scratch::new();
    write(&folder.0, &results).unwrap();
    let whole = folder.text("results.toml").unwrap();
    assert_eq!(read_from::<Results>("results.toml", &whole).value, Some(results.clone()));
    let edits = [
        ("    3,\n    false,\n", "    0,\n    false,\n"),
        ("    3,\n    false,\n", "    3,\n    false,\n], [\n    3,\n    true,\n"),
        ("day = \"2026-12-05\"\nfirst", "day = \"2026-12-03\"\nfirst"),
    ];
    for (own, edited) in edits {
        assert!(whole.contains(own), "{own} is not in {whole}");
        let found = read_from::<Results>("results.toml", &whole.replace(own, edited));
        assert_eq!(found.set_aside.as_deref(), Some("results.damaged.toml"), "{edited}");
    }
    results.last = vec![results.last[0]; 21];
    assert!(write(&folder.0, &results).is_err(), "more games than are kept");
}

#[test]
fn the_earlier_versions_scores_are_taken_over_until_there_are_results() {
    let folder = Scratch::new();
    let old = r#"{"classic": {"normal-wrap-around-large": 420, "no-such-choice": 9},
        "mazes": {"fast": 130}, "furthest_level": 90, "last": {"mode": "mazes"}}"#;
    folder.put("scores.json", old.as_bytes());
    let opened = open(&folder.0, Place::Window, false);
    let mut results = opened.results;
    assert!(opened.folder.set_aside().is_empty());
    let best = results.classic_best(BoardSize::Large, Edges::WrapAround, Speed::Normal);
    assert_eq!(best, [Best { points: 420, when: None }]);
    assert_eq!(
        (results.classic.len(), results.maze_best(Speed::Fast), results.reached),
        (1, 130, 20)
    );
    results.maze_cleared(1, false);
    drop(opened.folder);
    write(&folder.0, &results).unwrap();
    assert_eq!(folder.text("scores.json").unwrap(), old);
    folder.put("scores.json", b"{}");
    assert_eq!(open(&folder.0, Place::Window, false).results, results);
}

#[test]
fn an_earlier_versions_file_that_is_damaged_or_too_big_is_passed_over() {
    let too_big = format!("{{\"furthest_level\": 9{}}}", " ".repeat(64 << 10));
    for old in ["{\"classic\": 3}", &too_big] {
        let folder = Scratch::new();
        folder.put("scores.json", old.as_bytes());
        assert_eq!(open(&folder.0, Place::Window, false).results, Results::default());
    }
}

#[test]
fn a_game_under_way_comes_back_whole_until_it_is_over() {
    let folder = Scratch::new();
    let keep = |game: &Game| UnderWay::of(game).map(|kept| write(&folder.0, &kept).unwrap());
    assert_eq!(UnderWay::read(&folder.0), None);
    let mut game = new_game(CLASSIC);
    game.turn(Player::Leaf, Direction::Up);
    game.step();
    keep(&game);
    assert_eq!(UnderWay::read(&folder.0), Some(game.clone()));
    assert_eq!(keep(&new_game(Choice::Two)), None, "a game for two leaves it");
    for _ in 0..30 {
        game.step();
    }
    keep(&game);
    assert_eq!(UnderWay::read(&folder.0), None);
}

#[test]
fn a_file_of_a_game_that_cannot_go_on_is_damaged() {
    let folder = Scratch::new();
    write(&folder.0, &UnderWay::of(&new_game(CLASSIC)).unwrap()).unwrap();
    let whole = folder.text("under-way.toml").unwrap();
    let edits = [
        ("tries = 3", "tries = 200"),
        ("status = \"Waiting\"", "status = \"Cleared\""),
        ("status = \"Waiting\"", "status = { Over = \"Filled\" }"),
    ];
    for (own, edited) in edits {
        assert!(whole.contains(own), "{own} is not in {whole}");
        let found = read_from::<UnderWay>("under-way.toml", &whole.replacen(own, edited, 1));
        assert_eq!(found.set_aside.as_deref(), Some("under-way.damaged.toml"), "{edited}");
    }
}

#[test]
fn the_games_are_in_one_place_and_the_other_is_told_where_and_may_ask() {
    let folder = Scratch::new();
    let window = open(&folder.0, Place::Window, false).folder;
    assert!(window.has_turn());
    let terminal = open(&folder.0, Place::Terminal, false).folder;
    assert_eq!(Place::Terminal.elsewhere(&terminal), Some((Place::Window, false)));
    assert_eq!(Turn::asked(&folder.0), None);
    let terminal = open(&folder.0, Place::Terminal, true).folder;
    assert_eq!(Place::Terminal.elsewhere(&terminal), Some((Place::Window, true)));
    assert_eq!(Turn::asked(&folder.0).as_deref(), Some("terminal"));
    drop(window);
    assert!(open(&folder.0, Place::Terminal, true).folder.is_here());
    // Two terminals are two places too, and a word that is lost is no
    // reason to play in both.
    let _terminal = Turn::take(&folder.0, "terminal").unwrap();
    let second = open(&folder.0, Place::Terminal, false).folder;
    assert_eq!(Place::Terminal.elsewhere(&second), Some((Place::Terminal, false)));
    assert_eq!(Place::Window.beside(""), Place::Terminal);
}

#[test]
fn a_folder_that_cannot_be_written_is_told_of_and_games_go_on() {
    let folder = Scratch::new();
    fs::create_dir(folder.0.join("turn.lock")).unwrap();
    let opened = open(&folder.0, Place::Window, true);
    assert!(opened.folder.is_here() && opened.folder.refused().is_some());
}
