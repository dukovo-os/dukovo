// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the results hold, and what of all that is kept comes back from the
//! disk, each rule in a folder of its own.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use dukui::stored::{Found, read, write};
use dukui::time::Date;

use super::*;
use crate::app::samples::{self, STAGES};
use crate::rules::seen::{Brought, Seen};
use crate::rules::tests::player::{Hands, Player, THINKS};
use crate::rules::{Choice, Speed};

/// A folder that goes when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("zappers-kept-{}-{number}", std::process::id());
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

/// A game that ended at `stage` with `points`.
fn ended(stage: u8, points: u32) -> Seen {
    let mut seen = samples::game(STAGES).seen();
    (seen.stage, seen.score, seen.played_ms) = (stage, points, 1_000);
    seen
}

/// A game that has just cleared `stage`.
fn cleared(stage: u8, none_lost: u32) -> Seen {
    let brought = Brought { accuracy: 70, points: 700, none_lost };
    Seen { brought: Some(brought), ..ended(stage, 900) }
}

#[test]
fn a_best_list_holds_ten_and_says_the_place_and_the_best_before() {
    let mut results = Results::default();
    let first = results.record(&ended(1, 500), STAGES, day(1));
    assert_eq!(first, Recorded { before: 0, best: true, place: Some(1) });
    for points in [800, 200, 800] {
        results.record(&ended(1, points), STAGES, day(1));
    }
    let third = results.record(&ended(2, 700), STAGES, day(1));
    assert_eq!(third, Recorded { before: 800, best: false, place: Some(3) });
    for points in 1000..1010 {
        results.record(&ended(3, points), STAGES, day(1));
    }
    let best: Vec<u32> =
        results.best_list(Way::Stages, Speed::Normal).iter().map(|best| best.points).collect();
    assert_eq!(best, (1000..1010).rev().collect::<Vec<_>>());
    assert_eq!(results.record(&ended(1, 1), STAGES, day(1)).place, None);
    assert!(results.best_list(Way::Stages, Speed::Fast).is_empty(), "each speed has its own");
    for _ in 0..10 {
        results.record(&ended(1, 0), STAGES, day(2));
    }
    assert_eq!((results.last.len(), results.last[0].day), (20, day(2)));
}

#[test]
fn a_game_with_help_is_counted_apart_and_enters_no_best_list_and_no_gold() {
    let mut results = Results::default();
    let seen = Seen { helped: true, ..ended(4, 900) };
    assert_eq!(results.record(&seen, STAGES, day(1)), Recorded::default());
    assert!(results.lists.is_empty());
    assert_eq!(results.best_with(STAGES, 900, true), 0);
    assert_eq!(results.best_with(STAGES, 900, false), 900);
    assert_eq!((results.helped.games, results.unaided.games), (1, 0));
    results.stage_cleared(&Seen { helped: true, ..cleared(1, 500) });
    assert_eq!((results.sky.len(), results.gold()), (1, 0));
    assert_eq!((results.helped.stages, results.unaided.stages), (1, 0));
}

#[test]
fn a_figure_in_gold_stays_so_and_the_way_goes_on_after_the_last_boss() {
    let mut results = Results::default();
    assert_eq!((results.reached, results.goes_on_from()), (1, 1));
    for stage in 1..=6 {
        results.stage_cleared(&cleared(stage, if stage == 2 { 500 } else { 0 }));
    }
    results.stage_cleared(&cleared(2, 0));
    assert_eq!((results.reached, results.goes_on_from(), results.gold()), (7, 6, 1));
    assert!(!results.has_endless());
    results.stage_cleared(&cleared(20, 0));
    assert!(results.has_endless());
    assert_eq!((results.reached, results.goes_on_from()), (20, 16));
}

#[test]
fn a_stage_alone_has_a_best_of_its_own_once_it_is_cleared() {
    let mut results = Results::default();
    let alone = Choice::One { stage: 3, speed: Speed::Normal };
    results.record(&ended(3, 400), alone, day(1));
    assert_eq!(results.best(alone), 0, "it was lost");
    results.stage_cleared(&cleared(3, 0));
    let recorded = results.record(&cleared(3, 0), alone, day(1));
    assert_eq!((recorded.best, results.best(alone)), (true, 900));
    assert!(results.lists.is_empty());
    let lost = results.record(&ended(3, 1_200), alone, day(1));
    assert_eq!((lost.best, results.best(alone)), (false, 900), "the stage was not cleared again");
}

/// What the file of `text` under `name` reads as.
fn read_from<T: dukui::StoredFile>(name: &str, text: &str) -> Found<T> {
    let folder = Scratch::new();
    folder.put(name, text.as_bytes());
    read(&folder.0).unwrap()
}

fn some_results() -> Results {
    let mut results = Results::default();
    results.stage_cleared(&cleared(1, 500));
    results.stage_cleared(&cleared(2, 0));
    results.record(&ended(3, 1700), STAGES, day(1));
    results.record(&ended(2, 900), Choice::Endless { speed: Speed::Fast }, day(2));
    results
}

#[test]
fn results_come_back_as_they_were() {
    let folder = Scratch::new();
    let results = some_results();
    write(&folder.0, &results).unwrap();
    assert_eq!(open(&folder.0, false).results, results);
}

#[test]
fn results_that_no_game_brings_are_damaged() {
    let folder = Scratch::new();
    write(&folder.0, &some_results()).unwrap();
    let whole = folder.text("results.toml").unwrap();
    let edits = [
        ("reached = 3", "reached = 0"),
        ("reached = 3", "reached = 21"),
        ("gold = false\nstage = 2", "gold = false\nstage = 1"),
        ("gold = false\nstage = 2", "gold = false\nstage = 200"),
    ];
    for (own, edited) in edits {
        assert!(whole.contains(own), "{own} is not in {whole}");
        let found = read_from::<Results>("results.toml", &whole.replacen(own, edited, 1));
        assert_eq!(found.set_aside.as_deref(), Some("results.damaged.toml"), "{edited}");
    }
    let mut more = some_results();
    more.last = vec![more.last[0]; 21];
    assert!(write(&folder.0, &more).is_err(), "more games than are kept");
}

#[test]
fn the_earlier_versions_best_scores_are_taken_over_until_there_are_results() {
    let folder = Scratch::new();
    let old = r#"{"relaxed": {"score": 0, "stage": 0}, "normal": {"score": 4210, "stage": 9},
        "fast": {"score": 130, "stage": 2}, "last": {"speed": "normal"}}"#;
    folder.put("scores.json", old.as_bytes());
    let opened = open(&folder.0, false);
    assert!(opened.folder.set_aside().is_empty());
    let mut results = opened.results;
    assert_eq!(results.earlier, [(Speed::Normal, 4210), (Speed::Fast, 130)]);
    assert!(results.lists.is_empty(), "they stand under a name of their own");
    results.stage_cleared(&cleared(1, 0));
    drop(opened.folder);
    write(&folder.0, &results).unwrap();
    assert_eq!(folder.text("scores.json").unwrap(), old, "the file is never changed");
    folder.put("scores.json", b"{}");
    assert_eq!(open(&folder.0, false).results, results);
}

#[test]
fn an_earlier_versions_file_that_is_damaged_or_too_big_is_passed_over() {
    let too_big = format!("{{\"normal\": {{\"score\": 9, \"stage\": 1}}{}}}", " ".repeat(64 << 10));
    for old in ["{\"normal\": 3}", "no json", &too_big] {
        let folder = Scratch::new();
        folder.put("scores.json", old.as_bytes());
        assert_eq!(open(&folder.0, false).results, Results::default());
    }
}

#[test]
fn a_game_under_way_comes_back_whole_until_it_is_over() {
    let folder = Scratch::new();
    let keep = |game: &Game| write(&folder.0, &UnderWay::of(game)).unwrap();
    assert_eq!(open(&folder.0, false).under_way, None);
    let game = samples::flown();
    keep(&game);
    assert_eq!(open(&folder.0, false).under_way.as_ref(), Some(&*game));
    keep(&samples::over(&game));
    assert_eq!(open(&folder.0, false).under_way, None);
}

#[test]
fn a_fight_comes_back_whole_with_any_of_its_parts_gone() {
    let folder = Scratch::new();
    for (stage, parts) in [(5, 3), (10, 1), (15, 4), (20, 4)] {
        let mut game = samples::game(samples::alone(stage));
        let mut player = Player::new(Hands::Practiced, 7);
        let mut gone = vec![false; parts];
        for turn in 0_u32.. {
            let Some(boss) = game.seen().boss else { break };
            gone[boss.parts.iter().filter(|part| part.left == 0).count()] = true;
            if turn.is_multiple_of(45) {
                write(&folder.0, &UnderWay::of(&game)).unwrap();
                assert_eq!(open(&folder.0, false).under_way.as_ref(), Some(&game));
            }
            let input = player.plays(&game);
            for _ in 0..THINKS {
                game.step(input).for_each(drop);
            }
        }
        assert!(gone.iter().all(|seen| *seen), "stage {stage}: {gone:?}");
    }
}

#[test]
fn a_file_of_a_game_that_cannot_go_on_is_damaged() {
    let folder = Scratch::new();
    write(&folder.0, &UnderWay::of(&samples::game(STAGES))).unwrap();
    let whole = folder.text("under-way.toml").unwrap();
    let edits = [("ships = 3", "ships = 200"), ("stage = 1", "stage = 99")];
    for (own, edited) in edits {
        assert!(whole.contains(own), "{own} is not in {whole}");
        let found = read_from::<UnderWay>("under-way.toml", &whole.replacen(own, edited, 1));
        assert_eq!(found.set_aside.as_deref(), Some("under-way.damaged.toml"), "{edited}");
    }
}

#[test]
fn the_games_are_in_one_window_and_another_one_may_ask() {
    let folder = Scratch::new();
    let first = open(&folder.0, false).folder;
    assert!(first.has_turn());
    let second = open(&folder.0, false).folder;
    assert!(!second.is_here() && !second.is_asked_for());
    assert!(open(&folder.0, true).folder.is_asked_for());
    drop(first);
    assert!(open(&folder.0, true).folder.is_here());
}

#[test]
fn a_folder_that_cannot_be_written_is_told_of_and_games_go_on() {
    let folder = Scratch::new();
    fs::create_dir(folder.0.join("turn.lock")).unwrap();
    let opened = open(&folder.0, true);
    assert!(opened.folder.is_here() && opened.folder.refused().is_some());
}
