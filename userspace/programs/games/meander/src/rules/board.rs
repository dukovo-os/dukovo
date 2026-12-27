// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The board: its cells, what stands on them, how a snake gets from one to
//! the next, and the breadth-first search over it.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::Hit;

/// A cell, counted from the top left one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cell {
    /// From the left.
    pub x: u8,
    /// From the top.
    pub y: u8,
}

/// A way on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    /// Toward the top.
    Up,
    /// Toward the bottom.
    Down,
    /// Toward the left.
    Left,
    /// Toward the right.
    Right,
}

impl Direction {
    /// The four ways.
    pub const ALL: [Direction; 4] =
        [Direction::Up, Direction::Down, Direction::Left, Direction::Right];

    /// The way back.
    #[must_use]
    pub fn back(self) -> Direction {
        match self {
            Direction::Up => Direction::Down,
            Direction::Down => Direction::Up,
            Direction::Left => Direction::Right,
            Direction::Right => Direction::Left,
        }
    }

    /// Which axis the way runs along.
    #[must_use]
    pub fn axis(self) -> Axis {
        match self {
            Direction::Up | Direction::Down => Axis::UpDown,
            Direction::Left | Direction::Right => Axis::LeftRight,
        }
    }
}

/// The two ways a bridge can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Axis {
    /// Between left and right.
    LeftRight,
    /// Between top and bottom.
    UpDown,
}

/// What stands on a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tile {
    /// Grass, free to go on.
    Ground,
    /// A hedge.
    Hedge,
    /// A stone of today's garden.
    Stone,
    /// A pond.
    Water,
    /// A bridge over a pond, running along the axis.
    Bridge(Axis),
    /// A gate that opens once this many berries are eaten.
    Gate(u8),
    /// A turnstile, passed only this way.
    Turnstile(Direction),
    /// A lamp on its post.
    Lamp,
}

impl Tile {
    /// Whether a snake on this tile can only go straight on.
    pub(crate) fn holds_course(self) -> bool {
        matches!(self, Tile::Bridge(_) | Tile::Turnstile(_))
    }

    /// What a snake that goes `way` onto the tile hits, if it can't, with
    /// `eaten` berries.
    pub(crate) fn bars(self, way: Direction, eaten: u32) -> Option<Hit> {
        match self {
            Tile::Ground | Tile::Bridge(_) => None,
            Tile::Gate(after) => (eaten < u32::from(after)).then_some(Hit::Gate),
            Tile::Turnstile(only) => (only != way).then_some(Hit::Turnstile),
            Tile::Hedge => Some(Hit::Hedge),
            Tile::Stone => Some(Hit::Stone),
            Tile::Water => Some(Hit::Water),
            Tile::Lamp => Some(Hit::Lamp),
        }
    }

    /// Whether a snake that goes `way` over the tile passes under a bridge.
    pub(crate) fn under(self, way: Direction) -> bool {
        matches!(self, Tile::Bridge(axis) if axis != way.axis())
    }
}

/// The garden's cells and what stands on them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Board {
    pub(crate) columns: u8,
    pub(crate) rows: u8,
    /// Whether a snake that leaves one side comes back at the other.
    pub(crate) wraps: bool,
    /// Row by row, `columns * rows` of them.
    pub(crate) tiles: Vec<Tile>,
}

impl Board {
    pub(crate) fn open(columns: u8, rows: u8, wraps: bool) -> Board {
        let tiles = vec![Tile::Ground; usize::from(columns) * usize::from(rows)];
        Board { columns, rows, wraps, tiles }
    }

    pub(crate) fn len(&self) -> usize {
        self.tiles.len()
    }

    pub(crate) fn index(&self, cell: Cell) -> usize {
        usize::from(cell.y) * usize::from(self.columns) + usize::from(cell.x)
    }

    pub(crate) fn cell(&self, index: usize) -> Cell {
        let columns = usize::from(self.columns);
        Cell { x: (index % columns) as u8, y: (index / columns) as u8 }
    }

    pub(crate) fn has(&self, cell: Cell) -> bool {
        cell.x < self.columns && cell.y < self.rows
    }

    pub(crate) fn tile(&self, cell: Cell) -> Tile {
        self.tiles[self.index(cell)]
    }

    pub(crate) fn cells(&self) -> impl Iterator<Item = Cell> {
        (0..self.len()).map(|index| self.cell(index))
    }

    /// The cell next to `from` in `way`, or none beyond a wall.
    pub(crate) fn next(&self, from: Cell, way: Direction) -> Option<Cell> {
        let step = |at: u8, on: bool, size: u8| match (on, at) {
            (true, at) if at + 1 < size => Some(at + 1),
            (true, _) => self.wraps.then_some(0),
            (false, 0) => self.wraps.then(|| size - 1),
            (false, at) => Some(at - 1),
        };
        Some(match way {
            Direction::Up => Cell { y: step(from.y, false, self.rows)?, ..from },
            Direction::Down => Cell { y: step(from.y, true, self.rows)?, ..from },
            Direction::Left => Cell { x: step(from.x, false, self.columns)?, ..from },
            Direction::Right => Cell { x: step(from.x, true, self.columns)?, ..from },
        })
    }

    /// Where a snake that came to `from` going `heading` gets by going `way`,
    /// with `eaten` berries: the cell, or what it hits. Bodies are not looked
    /// at.
    pub(crate) fn go(&self, from: Cell, way: Direction, eaten: u32) -> Result<Cell, Hit> {
        let to = self.next(from, way).ok_or(Hit::Edge)?;
        self.tile(to).bars(way, eaten).map_or(Ok(to), Err)
    }

    /// The ways a snake that came to `at` going `heading` may go on.
    pub(crate) fn ways(&self, at: Cell, heading: Direction) -> impl Iterator<Item = Direction> {
        let held = self.tile(at).holds_course();
        Direction::ALL
            .into_iter()
            .filter(move |&way| if held { way == heading } else { way != heading.back() })
    }

    /// The fewest moves from `head`, going `heading`, to every cell that can
    /// be reached without turning back and without a place `taken` holds (a
    /// cell's index and whether under a bridge). The head's own cell is 0.
    ///
    /// The search is over the cells and the way each is entered, so it visits
    /// no more than four times the board's cells.
    pub(crate) fn reach(
        &self,
        head: Cell,
        heading: Direction,
        eaten: u32,
        taken: &dyn Fn(usize, bool) -> bool,
    ) -> Vec<Option<u32>> {
        let mut moves = vec![None; self.len()];
        let mut seen = vec![false; self.len() * 4];
        let mut queue = VecDeque::from([(head, heading, 0)]);
        moves[self.index(head)] = Some(0);
        seen[self.index(head) * 4 + heading as usize] = true;
        while let Some((at, heading, far)) = queue.pop_front() {
            for way in self.ways(at, heading) {
                let Ok(to) = self.go(at, way, eaten) else { continue };
                let index = self.index(to);
                if taken(index, self.tile(to).under(way)) || seen[index * 4 + way as usize] {
                    continue;
                }
                seen[index * 4 + way as usize] = true;
                moves[index].get_or_insert(far + 1);
                queue.push_back((to, way, far + 1));
            }
        }
        moves
    }
}
