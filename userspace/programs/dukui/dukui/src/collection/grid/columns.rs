// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a grid list's cells sit across it: how many there are side by
//! side, how wide each is and the room between them (section 13.1 of the
//! design).
//!
//! A row, the pointer, the keyboard's ring and a drop all ask [`Across`]
//! where a cell is, so they cannot disagree. When a press chooses the cell
//! beside the one under the pointer, compare the `Across` the list worked
//! out at its last layout with the one the row was laid out by.

/// Says how wide a grid list's cells are and how many sit side by side, for
/// `.columns(..)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridColumns {
    /// This many, sharing the width; at least one.
    Count(usize),
    /// As many of this width, in logical pixels, as fit, with what is left
    /// of the width shared between them and at both ends, as a file manager
    /// lays out icons.
    Spread(f64),
    /// As many as fit at this width or more, in logical pixels, sharing the
    /// width, as tiles are laid out.
    Fill(f64),
}

impl From<usize> for GridColumns {
    fn from(count: usize) -> GridColumns {
        GridColumns::Count(count)
    }
}

/// Says which way a grid list's items run, for `.flow(..)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridFlow {
    /// Across a row, then on to the row below; the grid scrolls down.
    #[default]
    Across,
    /// Down a column as far as the view is tall, then on to the column
    /// beside it; the grid scrolls sideways. Within sections each section's
    /// columns are as tall as its items need, and the grid scrolls down.
    Down,
}

/// The least a cell is taken to be wide.
const LEAST: f64 = 1.0;

/// How far widths may fall short of the room and still fit it, for sums
/// that rounding left a hair over.
const SLACK: f64 = 1e-6;

/// The cells side by side in a width: how many, how wide each is, where the
/// first starts and how far apart two of them start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Across {
    pub(in super::super) count: usize,
    pub(in super::super) width: f64,
    pub(in super::super) step: f64,
    /// The room before the first.
    before: f64,
    /// The room between two of them, and from a row to the next.
    pub(in super::super) gap: f64,
    /// The width that they stand in.
    room: f64,
}

impl Across {
    /// One cell, `width` wide.
    pub(in super::super) fn one(width: f64) -> Across {
        Across { count: 1, width, step: width, before: 0.0, gap: 0.0, room: width }
    }

    /// The cells `columns` asks for in `room`, at least `gap` apart.
    pub(in super::super) fn of(columns: GridColumns, gap: f64, room: f64) -> Across {
        let room = room.max(0.0);
        let shared = |count: usize| {
            let gaps = gap * (count - 1) as f64;
            let width = ((room - gaps) / count as f64).max(0.0);
            Across { count, width, step: width + gap, before: 0.0, gap, room }
        };
        let fitting = |width: f64| (((room + gap + SLACK) / (width + gap)) as usize).max(1);
        match columns {
            GridColumns::Count(count) => shared(count.max(1)),
            GridColumns::Fill(least) => shared(fitting(least.max(LEAST))),
            GridColumns::Spread(width) => {
                let width = width.max(LEAST);
                let count = fitting(width);
                let width = width.min(room);
                let taken = width * count as f64 + gap * (count - 1) as f64;
                let more = (room - taken).max(0.0) / (count + 1) as f64;
                Across { count, width, step: width + gap + more, before: more, gap, room }
            }
        }
    }

    /// As many cells `height` tall as fit in `room`, `gap` apart, for a
    /// column that is filled down: at least one.
    pub(in super::super) fn stacked(height: f64, gap: f64, room: f64) -> Across {
        let step = (height + gap).max(LEAST);
        let count = (((room.max(0.0) + gap + SLACK) / step) as usize).max(1);
        Across { count, width: height, step, before: 0.0, gap, room }
    }

    /// The cells `columns` asks for in the same room, as far apart.
    pub(in super::super) fn with(&self, columns: GridColumns) -> Across {
        Across::of(columns, self.gap, self.room)
    }

    /// The cell nearest to the middle of the cell `cell` of `other`, a row
    /// of other cells in the same room.
    pub(in super::super) fn along(&self, other: &Across, cell: usize) -> usize {
        self.nearest(other.start(cell) + other.width / 2.0)
    }

    /// Where the cell `cell` starts, from the start of the row.
    pub(in super::super) fn start(&self, cell: usize) -> f64 {
        self.before + self.step * cell as f64
    }

    /// The cell at `x` from the start of the row; none in the room around the
    /// cells.
    pub(in super::super) fn at(&self, x: f64) -> Option<usize> {
        let cell = self.nearest(x);
        (self.start(cell)..self.start(cell) + self.width).contains(&x).then_some(cell)
    }

    /// The cell at `x`, or the one before it where none is, or else the first.
    pub(in super::super) fn nearest(&self, x: f64) -> usize {
        if self.step <= 0.0 {
            return 0;
        }
        (((x - self.before).max(0.0) / self.step) as usize).min(self.count - 1)
    }

    /// The cells that the span from `from` to `to` touches.
    pub(in super::super) fn touched(&self, from: f64, to: f64) -> std::ops::Range<usize> {
        if to <= 0.0 || self.step <= 0.0 {
            return 0..0;
        }
        let first = self.nearest(from);
        // A span that starts in the room after a cell does not touch it.
        let first = if from >= self.start(first) + self.width { first + 1 } else { first };
        let last = (0..self.count).rev().find(|cell| self.start(*cell) < to);
        first..last.map_or(0, |last| last + 1).max(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_shares_the_width_between_its_cells() {
        let across = Across::of(GridColumns::Count(4), 0.0, 400.0);
        assert_eq!((across.count, across.width, across.step), (4, 100.0, 100.0));
        assert_eq!((across.start(0), across.gap), (0.0, 0.0));
        let gapped = Across::of(GridColumns::Count(2), 10.0, 210.0);
        assert_eq!((gapped.width, gapped.start(1)), (100.0, 110.0));
        assert_eq!(Across::of(GridColumns::Count(0), 0.0, 90.0).count, 1);
    }

    #[test]
    fn as_many_cells_of_a_width_as_fit_share_what_is_left_around_them() {
        let across = Across::of(GridColumns::Spread(100.0), 5.0, 350.0);
        assert_eq!((across.count, across.width), (3, 100.0));
        assert_eq!([0, 1, 2].map(|cell| across.start(cell)), [10.0, 125.0, 240.0]);
        assert_eq!([9.0, 10.0, 115.0, 340.0].map(|x| across.at(x)), [None, Some(0), None, None]);
        assert_eq!([0.0, 115.0, 350.0].map(|x| across.nearest(x)), [0, 0, 2]);
        assert_eq!((across.touched(0.0, 10.0), across.touched(0.0, 126.0)), (0..0, 0..2));
        let full = Across::of(GridColumns::Spread(100.0), 5.0, 310.0);
        assert_eq!((full.start(0), full.start(2)), (0.0, 210.0));
        assert_eq!(Across::of(GridColumns::Spread(100.0), 5.0, 310.0).count, 3, "just fits");
        assert_eq!(Across::of(GridColumns::Spread(100.0), 5.0, 309.0).count, 2);
    }

    #[test]
    fn cells_that_fill_are_as_wide_as_the_room_lets_them_be() {
        let across = Across::of(GridColumns::Fill(180.0), 10.0, 400.0);
        assert_eq!((across.count, across.width, across.step), (2, 195.0, 205.0));
    }

    #[test]
    fn a_room_narrower_than_a_cell_holds_one_that_fits_it() {
        for columns in [GridColumns::Spread(120.0), GridColumns::Fill(120.0)] {
            let across = Across::of(columns, 5.0, 80.0);
            assert_eq!((across.count, across.width), (1, 80.0), "{columns:?}");
        }
        assert_eq!(Across::of(GridColumns::Spread(120.0), 5.0, 0.0).at(0.0), None);
    }

    #[test]
    fn a_column_holds_the_cells_that_fit_whole_in_its_height() {
        let stacked = |room: f64| Across::stacked(24.0, 6.0, room).count;
        assert_eq!([84.0, 83.0, 0.0].map(stacked), [3, 2, 1]);
        assert_eq!(Across::stacked(24.0, 6.0, 84.0).start(2), 60.0);
    }

    #[test]
    fn a_point_between_two_cells_is_in_neither() {
        let across = Across::of(GridColumns::Count(2), 10.0, 210.0);
        assert_eq!(
            [0.0, 99.0, 105.0, 110.0, 209.0].map(|x| across.at(x)),
            [Some(0), Some(0), None, Some(1), Some(1)]
        );
        assert_eq!((across.at(-1.0), across.at(211.0)), (None, None));
        assert_eq!(across.nearest(105.0), 0);
    }

    #[test]
    fn a_span_touches_the_cells_it_reaches_into() {
        let across = Across::of(GridColumns::Count(3), 10.0, 320.0);
        assert_eq!(across.touched(0.0, 1.0), 0..1);
        assert_eq!(across.touched(50.0, 250.0), 0..3);
        assert_eq!(across.touched(102.0, 108.0), 1..1, "the room between two");
        assert_eq!(across.touched(102.0, 111.0), 1..2);
        assert_eq!(across.touched(-20.0, -5.0), 0..0);
    }

    #[test]
    fn other_columns_in_the_same_room_line_up_by_the_middle_of_a_cell() {
        let cards = Across::of(GridColumns::Count(2), 10.0, 410.0);
        let icons = cards.with(GridColumns::Count(4));
        assert_eq!(icons, Across::of(GridColumns::Count(4), 10.0, 410.0));
        assert_eq!([0, 1].map(|card| icons.along(&cards, card)), [0, 2]);
        assert_eq!([0, 1, 2, 3].map(|icon| cards.along(&icons, icon)), [0, 0, 1, 1]);
    }
}
