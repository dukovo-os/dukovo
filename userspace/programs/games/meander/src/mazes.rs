// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The twenty mazes, in four gardens of five, and the reader of their files
//! in `mazes/`.
//!
//! A file holds a line `name: …`, a line `garden: …` (Hedges, Water, Locks or
//! Night), an empty line, and the board's 20 rows of 28 letters:
//!
//! | Letter | The cell holds |
//! |---|---|
//! | `.` | grass |
//! | `#` | a hedge |
//! | `~` | water |
//! | `=` | a bridge that runs left and right |
//! | `H` | a bridge that runs up and down |
//! | `4`, `8` | a gate that opens after that many berries |
//! | `^` `v` `<` `>` | a turnstile, passed that way only |
//! | `*` | a lamp |
//! | `U` `D` `L` `R` | the snake's head at the start, going that way |
//!
//! The snake's body lies on the three cells behind the head. The sides of
//! every maze are walls. A file that is wrong is named with its line and
//! column.

use std::fmt;

use dukui::CommandArg;

use crate::rules::{Axis, Board, Cell, Direction, Tile};

/// How many mazes there are.
pub const COUNT: u8 = 20;
/// The first maze of the Night garden, where only what is lit is seen.
const FIRST_AT_NIGHT: u8 = 16;
const COLUMNS: u8 = 28;
const ROWS: u8 = 20;
/// The line of the file on which the first row of the board stands.
const FIRST_ROW: usize = 4;

const FILES: [&str; COUNT as usize] = [
    include_str!("../mazes/01-open-field.txt"),
    include_str!("../mazes/02-four-stones.txt"),
    include_str!("../mazes/03-the-divide.txt"),
    include_str!("../mazes/04-courtyard.txt"),
    include_str!("../mazes/05-crossroads.txt"),
    include_str!("../mazes/06-stepping-stones.txt"),
    include_str!("../mazes/07-the-ford.txt"),
    include_str!("../mazes/08-the-island.txt"),
    include_str!("../mazes/09-long-bridge.txt"),
    include_str!("../mazes/10-the-canal.txt"),
    include_str!("../mazes/11-the-comb.txt"),
    include_str!("../mazes/12-the-locks.txt"),
    include_str!("../mazes/13-switchback.txt"),
    include_str!("../mazes/14-turnstiles.txt"),
    include_str!("../mazes/15-the-vault.txt"),
    include_str!("../mazes/16-lamplight.txt"),
    include_str!("../mazes/17-the-orchard.txt"),
    include_str!("../mazes/18-spiral.txt"),
    include_str!("../mazes/19-fireflies.txt"),
    include_str!("../mazes/20-labyrinth.txt"),
];

/// The gardens, each of which brings one new thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Garden {
    /// Walls of hedge.
    Hedges,
    /// Ponds and bridges.
    Water,
    /// Gates and turnstiles.
    Locks,
    /// Darkness and lamps.
    Night,
}

/// What is wrong with a maze's file, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MazeError {
    /// The line, from 1.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
    /// What is wrong there.
    pub what: &'static str,
}

impl fmt::Display for MazeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.what)
    }
}

impl std::error::Error for MazeError {}

/// A maze read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maze {
    /// Its name.
    pub name: String,
    /// The garden it is in.
    pub garden: Garden,
    pub(crate) board: Board,
    pub(crate) start: Cell,
    pub(crate) heading: Direction,
}

/// Whether the maze of `number` is played in the dark; 0 is no maze.
pub(crate) fn is_night(number: u8) -> bool {
    number >= FIRST_AT_NIGHT
}

/// The maze of `number`, from 1 to [`COUNT`].
///
/// # Errors
///
/// A number with no maze, or a file that is wrong.
pub fn maze(number: u8) -> Result<Maze, MazeError> {
    let file = usize::from(number).checked_sub(1).and_then(|at| FILES.get(at));
    let none = MazeError { line: 1, column: 1, what: "there is no maze of this number" };
    read(file.ok_or(none)?)
}

/// Reads a maze's text.
fn read(text: &str) -> Result<Maze, MazeError> {
    let error = |line, column, what| MazeError { line, column, what };
    let mut lines = text.lines();
    let name = lines.next().and_then(|line| line.strip_prefix("name: ")).ok_or(error(
        1,
        1,
        "the first line is `name: ` and the maze's name",
    ))?;
    let garden = match lines.next().and_then(|line| line.strip_prefix("garden: ")) {
        Some("Hedges") => Garden::Hedges,
        Some("Water") => Garden::Water,
        Some("Locks") => Garden::Locks,
        Some("Night") => Garden::Night,
        _ => return Err(error(2, 1, "the second line is `garden: ` and a garden's name")),
    };
    if lines.next() != Some("") {
        return Err(error(3, 1, "the third line is empty"));
    }
    let mut board = Board::open(COLUMNS, ROWS, false);
    let mut start = None;
    for y in 0..ROWS {
        let line = FIRST_ROW + usize::from(y);
        let row = lines.next().ok_or(error(line, 1, "the board has 20 rows"))?;
        let mut letters = row.chars();
        for x in 0..COLUMNS {
            let column = usize::from(x) + 1;
            let letter = letters.next().ok_or(error(line, column, "a row has 28 letters"))?;
            let cell = Cell { x, y };
            let index = board.index(cell);
            let heading = match letter {
                'U' => Some(Direction::Up),
                'D' => Some(Direction::Down),
                'L' => Some(Direction::Left),
                'R' => Some(Direction::Right),
                _ => None,
            };
            if let Some(heading) = heading {
                if start.replace((cell, heading)).is_some() {
                    return Err(error(line, column, "the maze has a second start"));
                }
                continue;
            }
            board.tiles[index] = tile(letter).ok_or(error(line, column, "no such letter"))?;
        }
        if letters.next().is_some() {
            return Err(error(line, usize::from(COLUMNS) + 1, "a row has 28 letters"));
        }
    }
    let end = FIRST_ROW + usize::from(ROWS);
    if lines.next().is_some() {
        return Err(error(end, 1, "nothing follows the board"));
    }
    let (start, heading) = start.ok_or(error(end, 1, "the maze has no start"))?;
    let mut at = start;
    for _ in 1..4 {
        let behind = board.next(at, heading.back());
        at = behind.filter(|&cell| board.tile(cell) == Tile::Ground).ok_or(error(
            FIRST_ROW + usize::from(start.y),
            usize::from(start.x) + 1,
            "the three cells behind the start are grass",
        ))?;
    }
    Ok(Maze { name: name.to_owned(), garden, board, start, heading })
}

fn tile(letter: char) -> Option<Tile> {
    Some(match letter {
        '.' => Tile::Ground,
        '#' => Tile::Hedge,
        '~' => Tile::Water,
        '=' => Tile::Bridge(Axis::LeftRight),
        'H' => Tile::Bridge(Axis::UpDown),
        '4' => Tile::Gate(4),
        '8' => Tile::Gate(8),
        '^' => Tile::Turnstile(Direction::Up),
        'v' => Tile::Turnstile(Direction::Down),
        '<' => Tile::Turnstile(Direction::Left),
        '>' => Tile::Turnstile(Direction::Right),
        '*' => Tile::Lamp,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
