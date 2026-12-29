// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's checks of every maze, and the reader's errors.

use std::collections::{HashSet, VecDeque};

use super::{COUNT, FILES, Garden, Maze, MazeError, maze, read};
use crate::rules::{Cell, Direction, Tile};

fn all() -> Vec<Maze> {
    (1..=COUNT)
        .map(|number| maze(number).unwrap_or_else(|e| panic!("maze {number}: {e}")))
        .collect()
}

/// A cell and the way a snake entered it.
type Place = (usize, Direction);

/// Where a snake at `place` can go, with `eaten` berries.
fn on(maze: &Maze, (at, heading): Place, eaten: u32) -> Vec<Place> {
    let board = &maze.board;
    let cell = board.cell(at);
    board
        .ways(cell, heading)
        .filter_map(|way| Some((board.index(board.go(cell, way, eaten).ok()?), way)))
        .collect()
}

/// Every place reached from `from`.
fn reached(maze: &Maze, from: Place, eaten: u32) -> HashSet<(usize, u8)> {
    let mut seen = HashSet::from([(from.0, from.1 as u8)]);
    let mut queue = VecDeque::from([from]);
    while let Some(place) = queue.pop_front() {
        for next in on(maze, place, eaten) {
            if seen.insert((next.0, next.1 as u8)) {
                queue.push_back(next);
            }
        }
    }
    seen
}

/// Whether a snake can stand on `tile` with `eaten` berries.
fn free(tile: Tile, eaten: u32) -> bool {
    Direction::ALL.into_iter().any(|way| tile.bars(way, eaten).is_none())
}

/// The free cells a snake can go to from `cell`, or come from.
fn neighbors(maze: &Maze, cell: Cell, eaten: u32) -> Vec<Cell> {
    let board = &maze.board;
    Direction::ALL
        .into_iter()
        .filter_map(|way| {
            let next = board.next(cell, way)?;
            let (here, there) = (board.tile(cell), board.tile(next));
            let out = there.bars(way, eaten).is_none();
            let into = free(there, eaten) && here.bars(way.back(), eaten).is_none();
            (out || into).then_some(next)
        })
        .collect()
}

#[test]
fn the_twenty_mazes_have_the_designs_names_and_gardens() {
    let names: Vec<String> = all().into_iter().map(|maze| maze.name).collect();
    assert_eq!(
        names,
        [
            "Open Field",
            "Four Stones",
            "The Divide",
            "Courtyard",
            "Crossroads",
            "Stepping Stones",
            "The Ford",
            "The Island",
            "Long Bridge",
            "The Canal",
            "The Comb",
            "The Locks",
            "Switchback",
            "Turnstiles",
            "The Vault",
            "Lamplight",
            "The Orchard",
            "Spiral",
            "Fireflies",
            "Labyrinth",
        ]
    );
    let gardens = [Garden::Hedges, Garden::Water, Garden::Locks, Garden::Night];
    for (number, maze) in all().iter().enumerate() {
        assert_eq!(maze.garden, gardens[number / 5], "{}", maze.name);
    }
}

#[test]
fn every_garden_brings_what_it_is_named_for() {
    for maze in all() {
        let has = |wanted: fn(Tile) -> bool| maze.board.tiles.iter().any(|&tile| wanted(tile));
        let brings = match maze.garden {
            Garden::Hedges => has(|tile| tile == Tile::Hedge),
            Garden::Water => {
                has(|tile| tile == Tile::Water) && has(|tile| matches!(tile, Tile::Bridge(_)))
            }
            Garden::Locks => has(|tile| tile == Tile::Gate(4)) && has(|tile| tile == Tile::Gate(8)),
            Garden::Night => has(|tile| tile == Tile::Lamp),
        };
        assert!(brings, "{}", maze.name);
    }
}

#[test]
fn a_water_maze_has_a_bridge_a_snake_can_pass_under() {
    for maze in all().into_iter().filter(|maze| maze.garden == Garden::Water) {
        let board = &maze.board;
        let crossing = board.cells().any(|cell| {
            matches!(board.tile(cell), Tile::Bridge(_))
                && Direction::ALL
                    .into_iter()
                    .all(|way| board.next(cell, way).is_some_and(|next| free(board.tile(next), 0)))
        });
        assert!(crossing, "{}", maze.name);
    }
}

#[test]
fn every_free_cell_is_reached_and_left_again_with_gates_shut_half_open_and_open() {
    for maze in all() {
        let start = (maze.board.index(maze.start), maze.heading);
        for eaten in [0, 4, 8] {
            let places = reached(&maze, start, eaten);
            for cell in maze.board.cells().filter(|&c| free(maze.board.tile(c), eaten)) {
                let index = maze.board.index(cell);
                assert!(
                    places.iter().any(|&(at, _)| at == index),
                    "{} {eaten} {cell:?}",
                    maze.name
                );
            }
            // From every place a way leads back to the start's cell, so no
            // turnstile shuts anybody in.
            let places: Vec<Place> =
                places.iter().map(|&(at, way)| (at, Direction::ALL[usize::from(way)])).collect();
            let mut home: HashSet<(usize, u8)> = places
                .iter()
                .filter(|place| place.0 == start.0)
                .map(|&(at, way)| (at, way as u8))
                .collect();
            let mut grown = true;
            while grown {
                grown = false;
                for &(at, way) in &places {
                    if !home.contains(&(at, way as u8))
                        && on(&maze, (at, way), eaten)
                            .iter()
                            .any(|&(to, next)| home.contains(&(to, next as u8)))
                    {
                        home.insert((at, way as u8));
                        grown = true;
                    }
                }
            }
            assert_eq!(home.len(), places.len(), "{} with {eaten}", maze.name);
        }
    }
}

#[test]
fn six_free_cells_lie_ahead_at_the_start() {
    for maze in all() {
        let mut at = maze.start;
        for _ in 0..6 {
            at = maze.board.next(at, maze.heading).expect("on the board");
            assert_eq!(maze.board.tile(at), Tile::Ground, "{} {at:?}", maze.name);
        }
    }
}

#[test]
fn no_way_ends_blind_unless_it_is_under_three_cells_long() {
    for maze in all() {
        for eaten in [0, 4, 8] {
            for end in maze.board.cells().filter(|&c| free(maze.board.tile(c), eaten)) {
                let ways = neighbors(&maze, end, eaten);
                if ways.len() > 1 {
                    continue;
                }
                let (mut from, mut at, mut long) = (end, ways.first().copied(), 1);
                while let Some(cell) = at {
                    let next = neighbors(&maze, cell, eaten);
                    if next.len() != 2 {
                        break;
                    }
                    at = next.into_iter().find(|&other| other != from);
                    (from, long) = (cell, long + 1);
                }
                assert!(long < 3, "{} {eaten} {end:?}", maze.name);
            }
        }
    }
}

#[test]
fn a_wrong_file_is_named_with_its_line_and_column() {
    let at = |text: &str| {
        let MazeError { line, column, what } = read(text).expect_err("an error");
        assert!(!what.is_empty());
        (line, column)
    };
    assert_eq!(at(""), (1, 1));
    assert_eq!(at("name: A\ngarden: Sand\n"), (2, 1));
    assert_eq!(at("name: A\ngarden: Water\n..\n"), (3, 1));
    assert_eq!(at("name: A\ngarden: Water\n\n"), (4, 1));
    let row = ".".repeat(28);
    let head = "name: A\ngarden: Water\n\n";
    assert_eq!(at(&format!("{head}..x\n")), (4, 3));
    assert_eq!(at(&format!("{head}...\n")), (4, 4));
    assert_eq!(at(&format!("{head}{row}.\n")), (4, 29));
    let blank = format!("{head}{}", format!("{row}\n").repeat(20));
    assert_eq!(at(&blank), (24, 1), "no start");
    assert_eq!(at(&format!("{}{row}\n", FILES[0])), (24, 1));
    assert_eq!(at(&blank.replacen('.', "é", 1)), (4, 1));
    assert_eq!(at(&blank.replacen('.', "R", 1)), (4, 1), "no room behind");
    assert_eq!(at(&blank.replacen("...", "R.R", 1)), (4, 3));
    assert_eq!(read(&blank.replacen('.', "L", 1)).expect("a maze").name, "A");
    assert!(maze(0).is_err() && maze(COUNT + 1).is_err());
}

#[test]
fn a_file_cut_off_anywhere_is_an_error() {
    let good = FILES[11];
    for end in 0..good.len() - 1 {
        assert!(read(&good[..end]).is_err(), "{end}");
    }
}
