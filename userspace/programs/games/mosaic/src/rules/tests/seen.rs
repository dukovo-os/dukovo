// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is seen of a game under way does not follow from its mines.

use dukui::Random;

use super::{Event, Game, Kind, Size, State, Status, at, rigged};
use crate::pictures::{picture, render};

#[test]
fn two_games_that_differ_only_in_mines_are_seen_alike() {
    // The same numbers around the left side, other mines behind them.
    let mut one = rigged(&["..*..*", "..*...", "..*...", "..*..*", "..*.*.", "..*..."]);
    let mut other = rigged(&["..*...", "..*.*.", "..**..", "..*...", "..*..*", "..*..."]);
    assert_ne!(one.mines, other.mines);
    for game in [&mut one, &mut other] {
        game.open(at(0, 0));
        game.flag(at(2, 0));
        game.flag(at(5, 5));
        game.add_time(100);
    }
    assert_eq!(one.seen(), other.seen());
}

#[test]
fn what_is_needed_is_told_only_when_the_game_is_over() {
    let mut game = Game::new(Size::Small, Kind::Any, 4, 0);
    let events = game.open(at(0, 0));
    assert!(matches!(events[0], Event::Opened(_)));
    assert_eq!(game.seen().needed, None);
}

/// Moves the mines of `game` that nothing seen depends on: those under closed
/// tiles beside no open one. Answers whether any moved.
fn move_hidden_mines(game: &mut Game, random: &mut Random) -> bool {
    let grid = game.grid();
    let hidden: Vec<usize> = (0..grid.len())
        .filter(|&tile| game.tiles[tile] != State::Open && game.tiles[tile] != State::Marked)
        .filter(|&tile| grid.around(tile).all(|near| game.tiles[near] != State::Open))
        .collect();
    let mut mines: Vec<bool> = hidden.iter().map(|&tile| game.mines[tile]).collect();
    let before = mines.clone();
    random.shuffle(&mut mines);
    for (&tile, &mine) in hidden.iter().zip(&mines) {
        game.mines[tile] = mine;
    }
    mines != before
}

#[test]
fn a_thousand_games_in_two_worlds_are_seen_and_pictured_alike() {
    let mut random = Random::from_seed(12);
    let mut moved = 0;
    for number in 0..1000 {
        let size = if number % 2 == 0 { Size::Small } else { Size::Medium };
        let mut one = Game::new(size, Kind::Any, number, 0);
        let grid = one.grid();
        // A board has at most 960 tiles.
        let cell = |random: &mut Random| grid.cell(random.below(grid.len() as u32) as usize);
        one.open(cell(&mut random));
        for _ in 0..random.below(12) {
            let tile = cell(&mut random);
            if random.below(3) == 0 {
                one.flag(tile);
            } else if !one.mines[grid.index(tile)] {
                one.open(tile);
            }
        }
        if one.status != Status::Playing {
            continue;
        }
        let mut other = one.clone();
        moved += u32::from(move_hidden_mines(&mut other, &mut random));
        let (seen, twin) = (one.seen(), other.seen());
        assert_eq!(seen, twin, "game {number}");
        let pixels =
            |picture_number, cut| render(&picture(picture_number).expect("a picture"), cut, grid);
        if number % 50 == 0 {
            assert_eq!(pixels(seen.picture, seen.cut), pixels(twin.picture, twin.cut));
        }
    }
    assert!(moved > 500, "most games had another world: {moved}");
}
