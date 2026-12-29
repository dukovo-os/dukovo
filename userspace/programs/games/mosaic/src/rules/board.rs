// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sizes of a board, its kinds, and where its tiles lie. Tiles are kept
//! in a flat list, row by row.

use std::ops::RangeInclusive;

use dukui::CommandArg;
use serde::{Deserialize, Serialize};

/// A tile's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Cell {
    /// From 0 at the left.
    pub x: u8,
    /// From 0 at the top.
    pub y: u8,
}

/// The shape of a board: how many tiles lie across and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Tiles across.
    pub columns: u8,
    /// Tiles down.
    pub rows: u8,
}

impl Grid {
    /// How many tiles there are.
    #[must_use]
    pub fn len(self) -> usize {
        usize::from(self.columns) * usize::from(self.rows)
    }

    /// Whether the board has no tiles, which no board of a game does.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Whether `cell` is on the board.
    #[must_use]
    pub fn has(self, cell: Cell) -> bool {
        cell.x < self.columns && cell.y < self.rows
    }

    /// Where `cell`, which is on the board, stands in the flat list.
    #[must_use]
    pub fn index(self, cell: Cell) -> usize {
        usize::from(cell.y) * usize::from(self.columns) + usize::from(cell.x)
    }

    /// The tile at `index` of the flat list.
    #[must_use]
    pub fn cell(self, index: usize) -> Cell {
        let columns = usize::from(self.columns);
        // A board is at most 40 by 24 tiles, so both fit.
        Cell { x: (index % columns) as u8, y: (index / columns) as u8 }
    }

    /// The up to eight tiles around the one at `index`, row by row.
    pub fn around(self, index: usize) -> impl Iterator<Item = usize> {
        let Cell { x, y } = self.cell(index);
        let across = x.saturating_sub(1)..=x.saturating_add(1).min(self.columns - 1);
        (y.saturating_sub(1)..=y.saturating_add(1).min(self.rows - 1))
            .flat_map(move |v| across.clone().map(move |u| self.index(Cell { x: u, y: v })))
            .filter(move |&at| at != index)
    }
}

/// The sizes a board can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    /// 9 by 9 with 10 mines.
    Small,
    /// 16 by 16 with 40 mines.
    Medium,
    /// 30 by 16 with 99 mines.
    Large,
    /// A size of the person's own, within [`Size::COLUMNS`], [`Size::ROWS`]
    /// and [`Size::mine_limits`].
    Custom {
        /// Tiles across.
        columns: u8,
        /// Tiles down.
        rows: u8,
        /// The mines.
        mines: u16,
    },
}

impl Size {
    /// How wide a board of one's own can be.
    pub const COLUMNS: RangeInclusive<u8> = 5..=40;
    /// How tall a board of one's own can be.
    pub const ROWS: RangeInclusive<u8> = 5..=24;

    /// The fewest and most mines of a board that wide and tall: a tenth to a
    /// quarter of its tiles.
    #[must_use]
    pub fn mine_limits(columns: u8, rows: u8) -> RangeInclusive<u16> {
        let tiles = u16::from(columns) * u16::from(rows);
        tiles.div_ceil(10)..=tiles / 4
    }

    /// The nearest size there is: the numbers may be typed or come from a
    /// file somebody edited.
    #[must_use]
    pub fn within_bounds(self) -> Size {
        let Size::Custom { columns, rows, mines } = self else { return self };
        let columns = columns.clamp(*Size::COLUMNS.start(), *Size::COLUMNS.end());
        let rows = rows.clamp(*Size::ROWS.start(), *Size::ROWS.end());
        let limits = Size::mine_limits(columns, rows);
        Size::Custom { columns, rows, mines: mines.clamp(*limits.start(), *limits.end()) }
    }

    /// The board's shape.
    #[must_use]
    pub fn grid(self) -> Grid {
        let (columns, rows) = match self.within_bounds() {
            Size::Small => (9, 9),
            Size::Medium => (16, 16),
            Size::Large => (30, 16),
            Size::Custom { columns, rows, .. } => (columns, rows),
        };
        Grid { columns, rows }
    }

    /// How many mines the board holds.
    #[must_use]
    pub fn mines(self) -> u16 {
        match self.within_bounds() {
            Size::Small => 10,
            Size::Medium => 40,
            Size::Large => 99,
            Size::Custom { mines, .. } => mines,
        }
    }
}

/// What is promised about a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Kind {
    /// It can be cleared from the first press by reasoning alone.
    NoGuess,
    /// The mines lie anywhere, so a press may have to be a guess.
    Any,
}
