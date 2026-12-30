// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cells of a wall, and sets of them.

use serde::{Deserialize, Serialize};

/// The bricks across a wall, which fill the field from side to side.
pub const COLUMNS: u8 = 16;
/// The rows of a wall at most.
pub const ROWS: u8 = 14;
/// The bricks of the largest wall.
pub const CELLS: usize = COLUMNS as usize * ROWS as usize;

/// A place for a brick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cell {
    /// From 0 at the left.
    pub column: u8,
    /// From 0 at the top.
    pub row: u8,
}

impl Cell {
    /// The cell that comes at `index`, row by row.
    #[must_use]
    pub fn at(index: usize) -> Cell {
        let across = usize::from(COLUMNS);
        Cell { column: (index % across) as u8, row: (index / across) as u8 }
    }

    /// Where the cell comes, row by row.
    #[must_use]
    pub fn index(self) -> usize {
        usize::from(self.row) * usize::from(COLUMNS) + usize::from(self.column)
    }

    /// Whether a wall has this cell.
    #[must_use]
    pub fn is_in_wall(self) -> bool {
        self.column < COLUMNS && self.row < ROWS
    }

    /// The cell as far from the right as this one is from the left.
    #[must_use]
    pub fn mirrored(self) -> Cell {
        Cell { column: COLUMNS - 1 - self.column, ..self }
    }
}

/// A set of a wall's cells: a row is a word, and a cell a bit of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cells([u16; ROWS as usize]);

impl Cells {
    /// The top row.
    pub const TOP: Cells = Cells::of_row(0);
    /// The lowest row a wall can have.
    pub const LOWEST: Cells = Cells::of_row(ROWS - 1);
    /// The cells at the two side walls.
    pub const SIDES: Cells = Cells([1 | 1 << (COLUMNS - 1); ROWS as usize]);

    const fn of_row(row: u8) -> Cells {
        let mut rows = [0; ROWS as usize];
        rows[row as usize] = u16::MAX;
        Cells(rows)
    }

    /// Takes `cell` in.
    pub fn insert(&mut self, cell: Cell) {
        self.0[usize::from(cell.row)] |= 1 << cell.column;
    }

    /// Whether `cell` is one of them.
    #[must_use]
    pub fn contains(self, cell: Cell) -> bool {
        self.0[usize::from(cell.row)] & (1 << cell.column) != 0
    }

    /// How many there are.
    #[must_use]
    pub fn len(self) -> usize {
        self.0.iter().map(|row| row.count_ones() as usize).sum()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self == Cells::default()
    }

    /// Those that are in either set.
    #[must_use]
    pub fn or(self, other: Cells) -> Cells {
        Cells(std::array::from_fn(|row| self.0[row] | other.0[row]))
    }

    /// Those that are in both sets.
    #[must_use]
    pub fn and(self, other: Cells) -> Cells {
        Cells(std::array::from_fn(|row| self.0[row] & other.0[row]))
    }

    /// Those that are not in `other`.
    #[must_use]
    pub fn without(self, other: Cells) -> Cells {
        self.and(other.others())
    }

    /// The wall's cells that are not in the set.
    #[must_use]
    pub fn others(self) -> Cells {
        Cells(self.0.map(|row| !row))
    }

    /// The cells, row by row.
    pub fn iter(self) -> impl Iterator<Item = Cell> {
        (0..CELLS).map(Cell::at).filter(move |&cell| self.contains(cell))
    }

    /// Those of the set that a chain of its cells, edge to edge, joins to one
    /// of `from`.
    ///
    /// It sweeps the rows down and up again until nothing more is joined, and
    /// each sweep but the last joins a cell, so no wall keeps it going.
    #[must_use]
    pub fn joined_to(self, from: Cells) -> Cells {
        let rows = usize::from(ROWS);
        let mut joined = self.and(from);
        loop {
            let before = joined;
            for row in (0..rows).chain((0..rows).rev()) {
                let above = if row > 0 { joined.0[row - 1] } else { 0 };
                let below = if row + 1 < rows { joined.0[row + 1] } else { 0 };
                let mut line = joined.0[row] | ((above | below) & self.0[row]);
                loop {
                    let longer = line | ((line << 1 | line >> 1) & self.0[row]);
                    if longer == line {
                        break;
                    }
                    line = longer;
                }
                joined.0[row] = line;
            }
            if joined == before {
                return joined;
            }
        }
    }
}

impl FromIterator<Cell> for Cells {
    fn from_iter<I: IntoIterator<Item = Cell>>(cells: I) -> Cells {
        let mut set = Cells::default();
        for cell in cells {
            set.insert(cell);
        }
        set
    }
}
