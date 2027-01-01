// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands in a garden and never moves, as the painters look at it.

use crate::mazes;
use crate::rules::seen::Seen;
use crate::rules::{Axis, Board, Cell, Direction, Tile};

/// A garden without its gates' state, its snakes and its berries. A maze's is
/// whole also in the dark: how it lies is known from the look a person had at
/// its start, and the night is drawn over it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Plan {
    pub(crate) board: Board,
    /// Whether it is played in the dark.
    pub(crate) night: bool,
}

impl Plan {
    /// That of a game as it is seen.
    pub(crate) fn of(seen: &Seen) -> Plan {
        let number = seen.maze.map_or(0, |maze| maze.number);
        let board = mazes::maze(number).map_or_else(
            |_| {
                let tiles = seen.tiles.iter().map(|tile| tile.unwrap_or(Tile::Ground)).collect();
                Board { columns: seen.columns, rows: seen.rows, wraps: seen.wraps, tiles }
            },
            |maze| maze.board,
        );
        Plan { board, night: mazes::is_night(number) }
    }

    /// What stands beside `cell` in `way`: none beyond the garden.
    pub(crate) fn beside(&self, cell: Cell, way: Direction) -> Option<Tile> {
        let to = self.board.next(cell, way)?;
        // The other side of a garden that leads round is not beside this one.
        let far = to.x.abs_diff(cell.x) + to.y.abs_diff(cell.y);
        (far == 1).then(|| self.board.tile(to))
    }

    /// Whether there is water in `cell`, under a bridge too.
    pub(crate) fn is_wet(&self, cell: Cell) -> bool {
        let water = |way| self.beside(cell, way) == Some(Tile::Water);
        match self.board.tile(cell) {
            Tile::Water => true,
            Tile::Bridge(Axis::LeftRight) => water(Direction::Up) || water(Direction::Down),
            Tile::Bridge(Axis::UpDown) => water(Direction::Left) || water(Direction::Right),
            _ => false,
        }
    }

    /// The cells on which `is` holds.
    pub(crate) fn where_is(&self, is: impl Fn(Tile) -> bool) -> impl Iterator<Item = Cell> {
        self.board.cells().filter(move |&cell| is(self.board.tile(cell)))
    }
}
