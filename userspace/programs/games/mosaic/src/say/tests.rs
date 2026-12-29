// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words for tiles, chances and reasons, in English.

use std::sync::atomic::AtomicBool;

use dukui::format;

use super::*;
use crate::pictures;
use crate::rules::{Game, Kind, Size};

fn said(text: &Text) -> String {
    format::in_words(text)
}

#[test]
fn a_tile_is_named_by_its_place_and_what_it_shows() {
    let mut seen = Game::new(Size::Small, Kind::NoGuess, 1, 0).seen();
    let cell = Cell { x: 6, y: 3 };
    let at = seen.size.grid().index(cell);
    let mut named = |shows: Tile| {
        seen.tiles[at] = shows;
        said(&tile(&seen, cell))
    };
    assert_eq!(named(Tile::Closed), "Row 4, column 7, closed");
    assert_eq!(named(Tile::Flagged), "Row 4, column 7, flagged");
    assert_eq!(named(Tile::Open(0)), "Row 4, column 7, clear");
    assert_eq!(named(Tile::Open(1)), "Row 4, column 7, 1 mine around it");
    assert_eq!(named(Tile::Open(3)), "Row 4, column 7, 3 mines around it");
}

#[test]
fn every_picture_has_a_name_and_a_line_for_a_win() {
    let names: Vec<String> = (0..pictures::COUNT).map(|at| said(&picture_name(at))).collect();
    for (at, name) in names.iter().enumerate() {
        assert_eq!(names.iter().filter(|other| *other == name).count(), 1, "{name}");
        let yours = said(&t!("picture-yours", picture = at + 1));
        assert!(yours.contains(name.as_str()), "{yours} is about {name}");
    }
}

#[test]
fn a_chance_is_said_as_people_say_it() {
    assert_eq!(said(&odds((1, 3))), "1 time in 3");
    assert_eq!(said(&odds((30, 100))), "1 time in 3");
    assert_eq!(said(&odds((2, 3))), "2 times in 3");
    assert_eq!(said(&odds((1, 2))), "1 time in 2");
    assert_eq!(said(&odds((99, 100))), "99 times in 100");
}

/// The reason for whatever loss there is takes at most four lines, and each
/// is a whole sentence that names no message.
#[test]
fn every_reason_is_told_in_at_most_four_sentences() {
    let going = AtomicBool::new(false);
    let mut told = 0;
    for number in 0..60 {
        let kind = if number % 2 == 0 { Kind::NoGuess } else { Kind::Any };
        let mut game = Game::new(Size::Medium, kind, number, 0);
        let grid = game.grid();
        for step in 0..200 {
            game.open(grid.cell((8 * 16 + 8 + step * 37) % grid.len()));
            if game.status() != Status::Playing {
                break;
            }
        }
        let Some(reason) = game.why(&going) else { continue };
        let words = why(&game.seen(), &reason);
        told += 1;
        assert!(words.steps.len() <= MOST_LINES, "{words:?}");
        let lines = words.steps.iter().chain([&words.about]);
        for line in lines.map(said) {
            let is_sentence = line.starts_with(char::is_uppercase) && line.ends_with(['.', ':']);
            assert!(is_sentence && !line.contains('{') && !line.contains(",,"), "{line}");
        }
    }
    assert!(told > 30, "{told} losses");
}
