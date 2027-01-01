// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's rules, each by example, and games played by the thousand.

use std::sync::atomic::AtomicBool;

use dukui::Random;
use dukui::time::Date;

use super::game::State;
use super::seen::Tile;
use super::{Cell, Event, Game, Grid, Kind, Size, Status};

mod games;
mod kept;
mod lay;
mod seen;
mod why;

fn at(x: u8, y: u8) -> Cell {
    Cell { x, y }
}

/// A board laid as `rows` draw it, `*` a mine, with nothing open. Its first
/// press is taken to have been the top left tile.
pub(crate) fn rigged(rows: &[&str]) -> Game {
    let mines: Vec<bool> = rows.iter().flat_map(|row| row.chars().map(|c| c == '*')).collect();
    let size = Size::Custom {
        columns: rows[0].len() as u8,
        rows: rows.len() as u8,
        mines: mines.iter().filter(|&&mine| mine).count() as u16,
    };
    assert_eq!(size, size.within_bounds(), "a board of a game");
    let mut game = Game::new(size, Kind::Any, 1, 0);
    game.mines = mines;
    game.start = Some(at(0, 0));
    game
}

/// The same board as anybody sees it with other mines under it: one that no
/// open number touches lies elsewhere. The board has to have been pressed.
pub(crate) fn other_world(game: &Game) -> Game {
    let mut other = game.clone();
    let hidden = |&at: &usize| {
        game.tiles[at] == State::Closed
            && game.grid().around(at).all(|near| game.tiles[near] != State::Open)
    };
    let mut hidden_ones = (0..game.tiles.len()).filter(hidden);
    let mine = hidden_ones.clone().find(|&at| game.mines[at]).expect("a mine out of sight");
    let free = hidden_ones.find(|&at| !game.mines[at]).expect("a safe tile out of sight");
    other.mines.swap(mine, free);
    assert_ne!(other.mines, game.mines);
    other
}

/// A 5 by 5 board with a wall of mines down its middle column but one.
fn walled() -> Game {
    rigged(&["..*..", "..*..", "..*..", "..*..", "....."])
}

#[test]
fn the_sizes_hold_the_mines_the_design_names() {
    for (size, columns, rows, mines) in
        [(Size::Small, 9, 9, 10), (Size::Medium, 16, 16, 40), (Size::Large, 30, 16, 99)]
    {
        assert_eq!(size.grid(), Grid { columns, rows });
        assert_eq!(size.mines(), mines);
        assert!(Size::mine_limits(columns, rows).contains(&mines));
    }
}

#[test]
fn a_size_of_ones_own_stays_between_a_tenth_and_a_quarter() {
    assert_eq!(Size::mine_limits(5, 5), 3..=6);
    assert_eq!(Size::mine_limits(40, 24), 96..=240);
    let asked = Size::Custom { columns: 200, rows: 1, mines: 9999 };
    assert_eq!(asked.within_bounds(), Size::Custom { columns: 40, rows: 5, mines: 50 });
}

#[test]
fn the_tiles_around_one_are_at_most_eight() {
    let grid = Grid { columns: 5, rows: 6 };
    assert_eq!(grid.around(0).collect::<Vec<_>>(), [1, 5, 6]);
    assert_eq!(grid.around(7).collect::<Vec<_>>(), [1, 2, 3, 6, 8, 11, 12, 13]);
    assert_eq!(grid.around(29).collect::<Vec<_>>(), [23, 24, 28]);
}

#[test]
fn the_first_press_opens_a_clearing() {
    for number in 0..200 {
        for size in [Size::Small, Size::Custom { columns: 5, rows: 5, mines: 6 }] {
            let mut game = Game::new(size, Kind::Any, number, 0);
            assert!(!game.is_laid());
            let events = game.open(at(4, 4));
            assert!(game.is_laid());
            assert_eq!(game.number_at(game.grid().index(at(4, 4))), 0);
            let Some(Event::Opened(opened)) = events.first() else { panic!("{events:?}") };
            assert_eq!(opened[0], at(4, 4));
            assert!(opened.len() >= 4);
        }
    }
}

#[test]
fn a_press_on_a_flag_is_not_the_first_press() {
    for number in 0..50 {
        let mut game = Game::new(Size::Small, Kind::Any, number, 0);
        game.flag(at(4, 4));
        assert_eq!(game.open(at(4, 4)), []);
        assert!(!game.is_laid());
        assert!(matches!(game.open(at(0, 8))[..], [Event::Opened(_), ..]));
        assert_eq!(game.number_at(game.grid().index(at(0, 8))), 0);
    }
}

#[test]
fn a_boards_number_and_first_press_give_its_mines() {
    let lay = |number, cell| {
        let mut game = Game::new(Size::Medium, Kind::Any, number, 0);
        game.lay(cell, &AtomicBool::new(false));
        game.mines
    };
    assert_eq!(lay(7, at(3, 3)), lay(7, at(3, 3)));
    assert_ne!(lay(7, at(3, 3)), lay(8, at(3, 3)));
}

#[test]
fn a_days_board_is_the_same_for_everybody_and_begins_open() {
    let day = Date::new(2026, 12, 26).expect("a day");
    let game = Game::today(day, 0);
    let other = Game::today(day, 0x00ff_ffff);
    assert_eq!(game.mines, other.mines);
    assert_eq!(game.tiles, other.tiles);
    assert_eq!(game.seen().day, Some(day));
    assert_eq!((game.size, game.kind), (Size::Medium, Kind::NoGuess));
    assert_eq!((game.status, game.presses), (Status::Waiting, 0));
    assert!(game.tiles.contains(&State::Open));
    assert_ne!(game.mines, Game::today(day.plus_days(1), 0).mines);
}

#[test]
fn a_picture_not_yet_found_comes_first() {
    let found = !(1 << 17) & 0x00ff_ffff;
    for number in 0..50 {
        assert_eq!(Game::new(Size::Small, Kind::Any, number, found).picture, 17);
        assert!(Game::new(Size::Small, Kind::Any, number, u32::MAX).picture < 24);
    }
}

#[test]
fn a_press_on_a_number_with_its_flags_opens_the_rest() {
    let mut game = walled();
    game.open(at(1, 1));
    assert_eq!(game.number_at(game.grid().index(at(1, 1))), 3);
    assert_eq!(game.open(at(1, 1)), []);
    for y in 0..3 {
        assert_eq!(game.flag(at(2, y)), [Event::Flagged(at(2, y))]);
    }
    let events = game.open(at(1, 1));
    let Some(Event::Opened(opened)) = events.first() else { panic!("{events:?}") };
    assert!(opened.contains(&at(0, 0)));
    assert_eq!(game.presses, 5);
}

#[test]
fn a_press_on_a_number_with_a_wrong_flag_hits_a_mine_and_opens_nothing() {
    let mut game = walled();
    game.open(at(1, 1));
    for cell in [at(2, 0), at(2, 1), at(1, 0)] {
        game.flag(cell);
    }
    let tiles = game.tiles.clone();
    assert_eq!(game.open(at(1, 1)), [Event::Lost(at(2, 2))]);
    assert_eq!(game.tiles, tiles);
    let seen = game.seen();
    assert_eq!(seen.tiles[game.grid().index(at(2, 2))], Tile::Blown);
    assert_eq!(seen.tiles[game.grid().index(at(1, 0))], Tile::Wrong);
    assert_eq!(seen.tiles[game.grid().index(at(2, 3))], Tile::Mine);
    assert_eq!(game.open(at(4, 4)), []);
    assert_eq!(game.flag(at(4, 4)), []);
}

#[test]
fn every_safe_tile_open_wins_and_shows_the_mines_as_flags() {
    let mut game = walled();
    game.open(at(0, 0));
    game.open(at(4, 0));
    assert_eq!(game.status, Status::Playing);
    let events = game.open(at(2, 4));
    assert!(matches!(events[..], [Event::Opened(_), Event::Won { .. }]), "{events:?}");
    let seen = game.seen();
    assert_eq!((seen.status, seen.mines_left, seen.needed), (Status::Won, 0, Some(3)));
    assert_eq!(seen.tiles.iter().filter(|&&tile| tile == Tile::Flagged).count(), 4);
}

#[test]
fn a_flag_keeps_its_tile_from_a_clearing_and_from_a_press() {
    let mut game = walled();
    game.flag(at(0, 4));
    assert_eq!(game.status, Status::Waiting);
    assert_eq!(game.open(at(0, 4)), []);
    game.open(at(0, 0));
    assert_eq!(game.tiles[game.grid().index(at(0, 4))], State::Flagged);
    assert_eq!(game.seen().mines_left, 3);
    assert_eq!(game.flag(at(0, 4)), [Event::Unflagged(at(0, 4))]);
}

#[test]
fn the_clock_runs_only_while_the_game_is_played() {
    let mut game = walled();
    game.add_time(500);
    assert_eq!(game.played_ms, 0);
    game.open(at(0, 0));
    game.add_time(500);
    game.add_time(250);
    assert_eq!(game.seen().played_ms, 750);
    game.open(at(2, 0));
    game.add_time(500);
    assert_eq!(game.seen().played_ms, 750);
}

#[test]
fn going_on_flags_the_mine_for_good_and_gives_no_time() {
    let mut game = walled();
    assert!(!game.go_on());
    game.open(at(0, 0));
    game.open(at(2, 0));
    assert!(game.go_on());
    let seen = game.seen();
    assert_eq!(seen.tiles[2], Tile::Marked);
    assert!(!seen.gives_time() && seen.gives_picture());
    assert_eq!(game.flag(at(2, 0)), []);
    assert_eq!(game.open(at(2, 0)), []);
}

#[test]
fn starting_again_keeps_the_board_and_gives_neither_time_nor_picture() {
    let mut game = Game::new(Size::Small, Kind::Any, 3, 0);
    game.start_again();
    assert!(!game.again);
    game.open(at(4, 4));
    let (mines, tiles) = (game.mines.clone(), game.tiles.clone());
    game.add_time(900);
    game.flag(at(0, 0));
    game.start_again();
    assert_eq!((&game.mines, &game.tiles), (&mines, &tiles));
    let seen = game.seen();
    assert_eq!((seen.status, seen.presses, seen.played_ms), (Status::Waiting, 1, 0));
    assert!(!seen.gives_time() && !seen.gives_picture());
}

#[test]
fn a_move_of_a_client_stays_marked() {
    let mut game = walled();
    game.mark_helped();
    game.open(at(0, 0));
    game.start_again();
    assert!(game.seen().helped);
}

#[test]
fn the_presses_needed_count_each_clearing_and_each_number_beside_none() {
    // Two clearings, and the tile of the bottom row beside neither.
    assert_eq!(walled().needed(), 3);
    let game = rigged(&["*.*.*", ".....", "*....", ".....", "....."]);
    // One clearing below, and the four numbers of the top that touch none.
    assert_eq!(game.needed(), 4);
}

/// Every tile of `game` that no mine lies on, opened, so that it is won.
fn clear(game: &mut Game, random: &mut Random) {
    let grid = game.grid();
    let mut order: Vec<usize> = (0..grid.len()).collect();
    random.shuffle(&mut order);
    for tile in order {
        if !game.mines[tile] && game.tiles[tile] == State::Closed {
            game.open(grid.cell(tile));
        }
    }
}
