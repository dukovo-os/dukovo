// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's checks of every stage, and the reader's errors. The figures
//! as they look are in a sheet that `cargo test sheet -- --ignored` writes
//! into the target folder.

use std::collections::HashSet;

use super::{COUNT, FILES, MOST_SEATS, Stage, StageError, read, stage};
use crate::rules::{Boss, First, HEIGHT, Kind, Moves, Place, WIDTH};

mod sheet;

fn all() -> Vec<&'static Stage> {
    (1..=COUNT)
        .map(|number| stage(number).unwrap_or_else(|error| panic!("stage {number}: {error}")))
        .collect()
}

fn figures() -> impl Iterator<Item = &'static Stage> {
    all().into_iter().filter(|stage| stage.boss.is_none())
}

fn apart(a: Place, b: Place) -> f64 {
    f64::from(a.x - b.x).hypot(f64::from(a.y - b.y)) / f64::from(Place::UNIT)
}

#[test]
fn the_twenty_stages_have_the_designs_names_and_bosses() {
    let names: Vec<&str> = all().iter().map(|stage| stage.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "First Light",
            "Two Wings",
            "The Hook",
            "Heron",
            "The Lantern",
            "Crosswind",
            "Long Tail",
            "The Gate",
            "Moth",
            "The Loom",
            "Ladder",
            "Chevron",
            "Anchor",
            "Little Sail",
            "The Orrery",
            "The Key",
            "Crown",
            "Pinwheel",
            "Umbrella",
            "The Zenith",
        ]
    );
    let bosses: Vec<(usize, Boss)> =
        (1..).zip(all()).filter_map(|(number, stage)| Some((number, stage.boss?))).collect();
    let wanted = [(5, Boss::Lantern), (10, Boss::Loom), (15, Boss::Orrery), (20, Boss::Zenith)];
    assert_eq!(bosses, wanted);
}

#[test]
fn a_figure_has_14_to_26_drones_and_5_to_9_stars_that_hang_together() {
    for stage in all() {
        assert!((5..=9).contains(&stage.stars.len()), "{}", stage.name);
        // Every star is reached from the first along the lines.
        let mut reached = HashSet::from([0]);
        for _ in &stage.stars {
            for &(a, b) in &stage.lines {
                if reached.contains(&a) || reached.contains(&b) {
                    reached.extend([a, b]);
                }
            }
        }
        assert_eq!(reached.len(), stage.stars.len(), "{}", stage.name);
    }
    for stage in figures() {
        assert!((14..=MOST_SEATS).contains(&stage.seats.len()), "{}", stage.name);
        for (number, one) in stage.seats.iter().enumerate() {
            for other in &stage.seats[..number] {
                let far = apart(one.place, other.place);
                assert!(far >= 31.0, "{}: two drones are {far} apart", stage.name);
            }
        }
    }
}

#[test]
fn a_figure_stays_in_the_upper_two_thirds_however_it_moves() {
    let edge = 14 * Place::UNIT;
    for stage in figures() {
        for steps in (0..20_000).step_by(7) {
            for seat in &stage.seats {
                let place = stage.moves.place(seat.place, steps);
                assert!((edge..=WIDTH - edge).contains(&place.x), "{}: {place:?}", stage.name);
                assert!((edge..=HEIGHT * 5 / 8).contains(&place.y), "{}: {place:?}", stage.name);
            }
        }
    }
}

#[test]
fn a_figure_begins_as_it_is_drawn() {
    for stage in figures() {
        for seat in &stage.seats {
            assert_eq!(stage.moves.place(seat.place, 0), seat.place, "{}", stage.name);
        }
    }
}

#[test]
fn waves_come_from_outside_and_stay_above_the_ship() {
    for stage in figures() {
        for wave in &stage.waves {
            for (number, &seat) in wave.seats.iter().enumerate() {
                let seat = stage.seats[usize::from(seat)].place;
                let mut way = wave.way(number, seat);
                let from = way.place();
                assert!(from.x < 0 || from.x > WIDTH || from.y < 0, "{}: {from:?}", stage.name);
                while !way.is_over() {
                    assert!(way.place().y < HEIGHT * 2 / 3 - 14 * Place::UNIT, "{}", stage.name);
                    way.go(320);
                }
                assert_eq!(way.place(), seat, "{}", stage.name);
            }
        }
    }
}

#[test]
fn each_stage_has_an_idea_of_its_own_and_they_get_harder() {
    let mut ideas: Vec<(std::mem::Discriminant<Moves>, First, u8, bool)> = Vec::new();
    for stage in figures() {
        let later = stage.waves.iter().any(|wave| wave.later);
        let moves = std::mem::discriminant(&stage.moves);
        let idea = (moves, stage.dives.first, stage.dives.together, later);
        assert!(!ideas.contains(&idea), "{} is like another", stage.name);
        ideas.push(idea);
    }
    let hits = |from: usize| -> u32 {
        let kinds = figures().skip(from).take(4).flat_map(|stage| &stage.seats);
        kinds.map(|seat| u32::from(seat.kind.hits())).sum()
    };
    let hits = [hits(0), hits(4), hits(8), hits(12)];
    assert!(hits.is_sorted(), "{hits:?}");
    // The first shows the two that are simple.
    assert!(all()[0].seats.iter().all(|seat| matches!(seat.kind, Kind::Dart | Kind::Kite)));
}

/// The text of the first stage with `old` in place of `new`.
fn edited(old: &str, new: &str) -> Result<Stage, StageError> {
    assert!(FILES[0].contains(old), "{old}");
    read(&FILES[0].replacen(old, new, 1))
}

#[test]
fn what_is_wrong_in_a_file_is_named_with_its_line_and_column() {
    let cases = [
        ("name: ", "nam: ", 1, 1),
        ("First Light", "A name that is far too long for a stage", 1, 7),
        ("moves: ", "movse: ", 2, 1),
        ("sways 12", "swims 12", 2, 8),
        ("sways 12", "sways 61", 2, 14),
        ("sways 12", "sways 12 3", 2, 17),
        ("dives: ", "", 3, 1),
        ("lowest 1", "highest 1", 3, 8),
        ("lowest 1", "lowest 6", 3, 15),
        ("lowest 1\n\n", "lowest 1\nstar\n", 4, 1),
        ("star A", "start A", 5, 1),
        ("star B", "star C", 6, 6),
        ("star B 285", "star B 7000", 6, 8),
        ("star B 285 140 Dart", "star B 285", 6, 12),
        ("star B 285 140 Dart", "star B 285 140 Darts", 6, 16),
        ("line A B", "line A Z", 13, 8),
        ("line A B", "line A A", 13, 1),
        ("line B C", "line B A", 14, 1),
        ("line A B Dart", "line A B Dart  Dart", 13, 15),
        ("wave bow left", "wave bend left", 21, 6),
        ("wave bow left", "wave bow up", 21, 10),
        ("E-F F F-G", "E-F F F-B", 21, 23),
        ("E-F F F-G", "E-F F E-F", 21, 23),
        ("wave bow left", "star I 20 30 Dart\nwave bow left", 21, 1),
        ("wave bow left E ", "wave bow left ", 23, 1),
    ];
    for (old, new, line, column) in cases {
        let error = edited(old, new).expect_err(new);
        assert_eq!((error.line, error.column), (line, column), "{new}: {error}");
    }
    let error = StageError { line: 3, column: 8, what: "no such order to dive in" };
    assert_eq!(edited("lowest", "high"), Err(error));
    assert_eq!(error.to_string(), "line 3, column 8: no such order to dive in");
    let boss = FILES[4];
    for (old, new, line, column) in [
        ("Lantern\n\n", "Lamp\n\n", 2, 7),
        ("Lantern\n\n", "Lantern\nstar\n", 3, 1),
        ("star A 240 45\n", "star A 240 45 Dart\n", 4, 15),
    ] {
        let error = read(&boss.replacen(old, new, 1)).expect_err(new);
        assert_eq!((error.line, error.column), (line, column), "{new}: {error}");
    }
    assert!(stage(0).is_err() && stage(COUNT + 1).is_err());
}

#[test]
fn no_text_makes_the_reader_panic() {
    let mut random = dukui::Random::from_seed(4);
    let words = ["star", "line", "wave", "A", "I-A", "-", "", "é", "9999999999", "\n", " ", "-1"];
    for file in FILES {
        for _ in 0..200 {
            let places: Vec<usize> = file.char_indices().map(|(at, _)| at).collect();
            let mut at = || *random.pick(&places).expect("a file has letters");
            let (a, b) = (at(), at());
            let (from, to) = (a.min(b), a.max(b).min(a.min(b) + 12));
            let to = (to..=file.len()).find(|&at| file.is_char_boundary(at)).unwrap_or(from);
            let word = random.pick(&words).expect("words");
            // An answer of either kind is right; a panic fails the test.
            let _ = read(&format!("{}{word}{}", &file[..from], &file[to..]));
        }
    }
}
