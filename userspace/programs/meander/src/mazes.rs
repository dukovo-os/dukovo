// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ten maze levels, drawn as text in `mazes/*.txt` and read in at
//! build time.
//!
//! A level is 20 rows of 28 characters. `#` is a wall, `.` a free cell, and the snake's head starts on the one cell
//! marked `>`, `<`, `^` or `v` for the way it heads, with its body on the
//! three cells behind. The tests below read every level and check that
//! each free cell can be reached from the start; when a level plays
//! strangely, open its text file first.

use crate::game::{Board, Cell, Direction, START_LENGTH};

/// How many levels there are.
pub const COUNT: u8 = 10;

/// How many columns every level has.
pub const WIDTH: i32 = 28;

/// How many rows every level has.
pub const HEIGHT: i32 = 20;

/// A level's name and its drawing.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    /// The name the menu and the screen reader give the level.
    pub name: &'static str,
    drawing: &'static str,
}

/// The levels in the order a run plays them.
pub const LEVELS: [Level; COUNT as usize] = [
    Level { name: "Open Field", drawing: include_str!("mazes/01-open-field.txt") },
    Level { name: "Four Stones", drawing: include_str!("mazes/02-four-stones.txt") },
    Level { name: "The Divide", drawing: include_str!("mazes/03-the-divide.txt") },
    Level { name: "Corners", drawing: include_str!("mazes/04-corners.txt") },
    Level { name: "Courtyard", drawing: include_str!("mazes/05-courtyard.txt") },
    Level { name: "The Comb", drawing: include_str!("mazes/06-the-comb.txt") },
    Level { name: "Crossroads", drawing: include_str!("mazes/07-crossroads.txt") },
    Level { name: "Switchback", drawing: include_str!("mazes/08-switchback.txt") },
    Level { name: "Spiral", drawing: include_str!("mazes/09-spiral.txt") },
    Level { name: "Labyrinth", drawing: include_str!("mazes/10-labyrinth.txt") },
];

/// A level read: its board and where the snake starts.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The walls.
    pub board: Board,
    /// The cell of the snake's head at the start.
    pub head: Cell,
    /// The way the snake starts out.
    pub heading: Direction,
}

/// Why a drawing could not be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    /// A row is longer or shorter than the first, or there are no rows.
    Ragged {
        /// The row, counted from 1.
        row: usize,
    },
    /// A character is none of `#`, `.`, `>`, `<`, `^` and `v`.
    Unknown {
        /// The row, counted from 1.
        row: usize,
        /// The column, counted from 1.
        column: usize,
    },
    /// No cell is marked as the start.
    NoStart,
    /// More than one cell is marked as the start.
    TwoStarts,
    /// The head's start or the cells behind it are a wall or off the
    /// board.
    BlockedStart,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Ragged { row } => write!(f, "row {row} is not as long as the first"),
            ReadError::Unknown { row, column } => {
                write!(f, "row {row}, column {column} is not one of # . > < ^ v")
            }
            ReadError::NoStart => write!(f, "no cell is marked as the start"),
            ReadError::TwoStarts => write!(f, "more than one cell is marked as the start"),
            ReadError::BlockedStart => {
                write!(f, "the start, or the {} cells behind it, is a wall", START_LENGTH - 1)
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// Reads a drawing: rows of `#` for a wall, `.` for a free cell and one
/// of `>`, `<`, `^` and `v` for the head's start.
///
/// # Errors
///
/// What the drawing gets wrong, as a [`ReadError`].
pub fn read(drawing: &str) -> Result<Layout, ReadError> {
    let rows: Vec<&str> = drawing.lines().collect();
    let width = rows.first().map_or(0, |row| row.chars().count());
    let mut walls = Vec::with_capacity(width * rows.len());
    let mut start = None;
    for (y, row) in rows.iter().enumerate() {
        if row.chars().count() != width {
            return Err(ReadError::Ragged { row: y + 1 });
        }
        for (x, mark) in row.chars().enumerate() {
            let heading = match mark {
                '#' | '.' => None,
                '>' => Some(Direction::Right),
                '<' => Some(Direction::Left),
                '^' => Some(Direction::Up),
                'v' => Some(Direction::Down),
                _ => return Err(ReadError::Unknown { row: y + 1, column: x + 1 }),
            };
            walls.push(mark == '#');
            if let Some(heading) = heading {
                let head = Cell { x: x as i32, y: y as i32 };
                if start.replace((head, heading)).is_some() {
                    return Err(ReadError::TwoStarts);
                }
            }
        }
    }
    if width == 0 {
        return Err(ReadError::Ragged { row: 1 });
    }
    let (head, heading) = start.ok_or(ReadError::NoStart)?;
    let board = Board::walled(width as i32, rows.len() as i32, walls);
    let mut behind = head;
    for _ in 0..START_LENGTH {
        if !board.contains(behind) || board.is_wall(behind) {
            return Err(ReadError::BlockedStart);
        }
        behind = behind.toward(heading.opposite());
    }
    Ok(Layout { board, head, heading })
}

/// The level `number`, from 1 to [`COUNT`].
///
/// # Panics
///
/// If `number` is not a level's number.
#[must_use]
pub fn level(number: u8) -> &'static Level {
    &LEVELS[usize::from(number - 1)]
}

/// The layout of the level `number`, from 1 to [`COUNT`].
///
/// # Panics
///
/// If `number` is not a level's number. The drawings are part of the
/// program and the tests below read each of them, so none fails to read.
#[must_use]
pub fn layout(number: u8) -> Layout {
    read(level(number).drawing).expect("a built-in level reads, as its test checks")
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::game::MAZE_FOOD_TO_CLEAR;

    fn every_level() -> impl Iterator<Item = (u8, Layout)> {
        (1..=COUNT).map(|number| (number, layout(number)))
    }

    #[test]
    fn every_level_reads_and_is_28_by_20() {
        for (number, layout) in every_level() {
            assert_eq!(layout.board.width(), WIDTH, "level {number}");
            assert_eq!(layout.board.height(), HEIGHT, "level {number}");
        }
    }

    #[test]
    fn every_level_has_a_wall_all_round_its_edge() {
        for (number, layout) in every_level() {
            let board = &layout.board;
            for x in 0..WIDTH {
                assert!(board.is_wall(Cell { x, y: 0 }), "level {number}, top at {x}");
                assert!(board.is_wall(Cell { x, y: HEIGHT - 1 }), "level {number}, bottom at {x}");
            }
            for y in 0..HEIGHT {
                assert!(board.is_wall(Cell { x: 0, y }), "level {number}, left at {y}");
                assert!(board.is_wall(Cell { x: WIDTH - 1, y }), "level {number}, right at {y}");
            }
        }
    }

    #[test]
    fn every_free_cell_can_be_reached_from_the_start() {
        for (number, layout) in every_level() {
            let board = &layout.board;
            let mut reached = HashSet::from([layout.head]);
            let mut waiting = vec![layout.head];
            while let Some(cell) = waiting.pop() {
                for way in [Direction::Up, Direction::Down, Direction::Left, Direction::Right] {
                    let Some(next) = board.next(cell, way) else { continue };
                    if !board.is_wall(next) && reached.insert(next) {
                        waiting.push(next);
                    }
                }
            }
            assert_eq!(reached.len(), board.open_cells(), "level {number}");
        }
    }

    #[test]
    fn every_start_has_six_free_cells_ahead() {
        for (number, layout) in every_level() {
            let mut cell = layout.head;
            for step in 1..=6 {
                cell = cell.toward(layout.heading);
                assert!(
                    layout.board.contains(cell) && !layout.board.is_wall(cell),
                    "level {number}, {step} ahead of the start"
                );
            }
        }
    }

    #[test]
    fn twelve_food_fit_on_every_level() {
        for (number, layout) in every_level() {
            let needed = START_LENGTH + MAZE_FOOD_TO_CLEAR as usize + 1;
            assert!(layout.board.open_cells() >= needed, "level {number}");
        }
    }

    #[test]
    fn the_levels_are_named_as_the_design_names_them() {
        let names: Vec<&str> = LEVELS.iter().map(|level| level.name).collect();
        assert_eq!(
            names,
            [
                "Open Field",
                "Four Stones",
                "The Divide",
                "Corners",
                "Courtyard",
                "The Comb",
                "Crossroads",
                "Switchback",
                "Spiral",
                "Labyrinth",
            ]
        );
    }

    #[test]
    fn every_level_is_a_different_drawing() {
        let drawings: HashSet<&str> = LEVELS.iter().map(|level| level.drawing).collect();
        assert_eq!(drawings.len(), LEVELS.len());
    }

    #[test]
    fn open_field_has_only_the_border() {
        let layout = layout(1);
        assert_eq!(layout.board.open_cells(), ((WIDTH - 2) * (HEIGHT - 2)) as usize);
    }

    #[test]
    fn four_stones_has_four_blocks_of_two_by_two() {
        let walls_inside = layout(1).board.open_cells() - layout(2).board.open_cells();
        assert_eq!(walls_inside, 4 * 4);
    }

    #[test]
    fn a_start_may_head_any_way() {
        let layout = read("#####\n#...#\n#...#\n#...#\n#.v.#\n#...#\n#...#\n#####").unwrap();
        assert_eq!(layout.heading, Direction::Down);
        assert_eq!(layout.head, Cell { x: 2, y: 4 });
        let layout = read("######\n#<...#\n######").unwrap();
        assert_eq!(layout.heading, Direction::Left);
    }

    #[test]
    fn a_drawing_with_a_fault_says_what_is_wrong() {
        let error = |drawing: &str| read(drawing).unwrap_err();
        assert_eq!(error("###\n##\n###"), ReadError::Ragged { row: 2 });
        assert_eq!(error(""), ReadError::Ragged { row: 1 });
        assert_eq!(error("#####\n#..x#\n#####"), ReadError::Unknown { row: 2, column: 4 });
        assert_eq!(error("#####\n#...#\n#####"), ReadError::NoStart);
        assert_eq!(error("######\n#>..>#\n######"), ReadError::TwoStarts);
        assert_eq!(error("######\n#.>..#\n######"), ReadError::BlockedStart);
        assert_eq!(
            error("#####\n#..x#\n#####").to_string(),
            "row 2, column 4 is not one of # . > < ^ v"
        );
    }
}
