// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the tiles of a board lie in a view. The side of a tile is a whole
//! number of the display's pixels, so that all tiles are alike and no line
//! between two is blurred.

use dukui::layout::{Point, Rect, Size};

use crate::rules::{Cell, Grid};

/// The smallest tile a board is made to fit with: below it the board
/// scrolls. The largest one, so that a small board in a large window stays a
/// board.
pub(crate) const SMALLEST: f64 = 16.0;
pub(crate) const LARGEST: f64 = 72.0;

/// A board in a view, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Field {
    pub(crate) grid: Grid,
    /// The side of a tile.
    pub(crate) cell: f64,
    /// The board's top left corner.
    pub(crate) corner: Point,
    /// The display's pixels in a logical one.
    pub(crate) scale: f64,
}

impl Field {
    /// A board of `grid` with tiles of about `cell` in the middle of a view
    /// of `size`.
    pub(crate) fn new(grid: Grid, cell: f64, size: Size, scale: f64) -> Field {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let whole = |length: f64| (length * scale).floor() / scale;
        let cell = whole(cell).max(1.0 / scale);
        let side = |view: f64, count: u8| whole(((view - cell * f64::from(count)) / 2.0).max(0.0));
        let corner = Point::new(side(size.width, grid.columns), side(size.height, grid.rows));
        Field { grid, cell, corner, scale }
    }

    /// The side of a tile with which a board of `grid` just fits into
    /// `size`, before it is held to a limit.
    pub(crate) fn fitting(grid: Grid, size: Size) -> f64 {
        (size.width / f64::from(grid.columns)).min(size.height / f64::from(grid.rows)).max(1.0)
    }

    /// How large the board is.
    pub(crate) fn size(&self) -> Size {
        Size::new(self.cell * f64::from(self.grid.columns), self.cell * f64::from(self.grid.rows))
    }

    /// Where the board lies.
    pub(crate) fn rect(&self) -> Rect {
        Rect::new(self.corner, self.size())
    }

    /// Where the tile at `cell` lies.
    pub(crate) fn place(&self, cell: Cell) -> Rect {
        let corner = Point::new(
            self.corner.x + self.cell * f64::from(cell.x),
            self.corner.y + self.cell * f64::from(cell.y),
        );
        Rect::new(corner, Size::new(self.cell, self.cell))
    }

    /// The tile at `point`, if one is there.
    pub(crate) fn at(&self, point: Point) -> Option<Cell> {
        let on = |from: f64, to: f64, count: u8| {
            let at = ((to - from) / self.cell).floor();
            // Within a count that is a u8.
            (at >= 0.0 && at < f64::from(count)).then_some(at as u8)
        };
        let x = on(self.corner.x, point.x, self.grid.columns)?;
        let y = on(self.corner.y, point.y, self.grid.rows)?;
        Some(Cell { x, y })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Grid = Grid { columns: 30, rows: 16 };

    #[test]
    fn every_tile_is_found_where_it_lies() {
        for scale in [1.0, 1.25, 2.0] {
            let size = Size::new(1023.0, 560.0);
            let field = Field::new(GRID, Field::fitting(GRID, size), size, scale);
            for index in 0..GRID.len() {
                let cell = GRID.cell(index);
                assert_eq!(field.at(field.place(cell).center()), Some(cell));
            }
            let outside = [Point::new(-1.0, 5.0), Point::new(1022.9, 5.0)];
            for point in outside {
                assert_eq!(field.at(point), None, "{point:?} at {scale}");
            }
        }
    }

    #[test]
    fn a_tile_is_a_whole_number_of_the_displays_pixels() {
        let field = Field::new(GRID, 33.77, Size::new(1100.0, 600.0), 1.25);
        let pixels = field.cell * 1.25;
        assert!((pixels - pixels.round()).abs() < 1e-9 && field.cell <= 33.77);
    }
}
