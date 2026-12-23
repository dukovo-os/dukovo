// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a grid list's widget does with the cell the person points at or
//! moves to: the pointer's place across a row names a cell, and Left and
//! Right move between the cells of a row, selecting as the arrows of a
//! list do (section 13.1 of the design).

use dukui_platform::{Key, Named};

use crate::layout::{Point, Rect, Size};
use crate::widget::{EventCx, Handled, KeyEvent};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::source::Gesture;
use super::super::widget::ListWidget;

impl ListWidget {
    /// The entry at `point` of the widget, and in a grid the cell of its
    /// row; none where no row is, as below the last, between two cells or
    /// over the scroll bar.
    pub(in super::super) fn under(&self, point: Point) -> Option<(Entry, usize)> {
        let entry = self.entry_at(point.y)?;
        let from_start = match self.direction {
            Direction::LeftToRight => point.x,
            Direction::RightToLeft => self.viewport.width - point.x,
        } - self.inset;
        if !(0.0..self.rows_width()).contains(&from_start) {
            return None;
        }
        let (Entry::Item(row), Some(grid), Some(snapshot)) =
            (entry, self.source.grid(), &self.snapshot)
        else {
            return Some((entry, 0));
        };
        let cell = self.across.at(from_start)?;
        let there =
            cell < grid.held(snapshot, row) && !self.in_gap_under(row, point.y + self.offset);
        there.then_some((entry, cell))
    }

    /// Where the cell `cell` of a grid's row is, which is at `row` in the
    /// widget. The whole row in a list.
    pub(in super::super) fn cell_place(&self, row: Rect, cell: usize) -> Rect {
        if self.source.grid().is_none() {
            return row;
        }
        let start = self.across.start(cell);
        let left = match self.direction {
            Direction::LeftToRight => row.left() + start,
            Direction::RightToLeft => row.right() - start - self.across.width,
        };
        let height = (row.height() - self.across.gap).max(0.0);
        Rect::new(Point::new(left, row.top()), Size::new(self.across.width, height))
    }

    /// Where the item of the row `row` in its cell `cell` is in the widget.
    pub(in super::super) fn item_place(&self, row: usize, cell: usize) -> Option<Rect> {
        let at = self.entries.index_of(Entry::Item(row))?;
        let left = match self.direction {
            Direction::LeftToRight => self.inset,
            Direction::RightToLeft => self.viewport.width - self.inset - self.rows_width(),
        };
        let corner = Point::new(left, self.entries.top(at) - self.offset);
        let place = Rect::new(corner, Size::new(self.rows_width(), self.entries.height(at)));
        Some(self.cell_place(place, cell))
    }

    /// The cell of its row that the keyboard is on, in a grid; none in a
    /// list, or on a section's header.
    pub(in super::super) fn focused_cell(&self) -> Option<usize> {
        let (Some(Entry::Item(row)), Some(snapshot)) = (self.keyboard_entry(), &self.snapshot)
        else {
            return None;
        };
        let grid = self.source.grid()?;
        Some(grid.cell_of(snapshot, self.source.item_of(snapshot, row, self.cell)))
    }

    /// Moves the keyboard to the next or the previous cell of its row for
    /// Right or Left, which are the other way round where text runs from
    /// the right. Returns none when the list has one cell to a row, the
    /// keyboard is on a section's header or `key` is another.
    pub(in super::super) fn move_cell(
        &mut self,
        cx: &mut EventCx<'_>,
        key: &KeyEvent,
    ) -> Option<Handled> {
        let (Some(Entry::Item(row)), Some(grid)) = (self.keyboard_entry(), self.source.grid())
        else {
            return None;
        };
        let snapshot = self.snapshot.as_ref()?;
        let held = key.modifiers();
        let forward = match key.key() {
            Key::Named(Named::Right) => cx.direction() == Direction::LeftToRight,
            Key::Named(Named::Left) => cx.direction() == Direction::RightToLeft,
            _ => return None,
        };
        if held.alt || held.logo {
            return None;
        }
        let cell = grid.cell_of(snapshot, self.item_at(row));
        let last = grid.held(snapshot, row).saturating_sub(1);
        let to = if forward { (cell + 1).min(last) } else { cell.saturating_sub(1) };
        if to == cell {
            return Some(Handled::Yes);
        }
        let next = self.source.item_of(snapshot, row, to);
        self.cell = to;
        if !held.control {
            let gesture = if held.shift { Gesture::Extend(next) } else { Gesture::Only(next) };
            self.select(cx, gesture);
        }
        cx.relayout();
        Some(Handled::Yes)
    }
}
