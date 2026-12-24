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
    /// The cell of a row that the pointer at `x` across a widget `width`
    /// wide, whose text runs `direction`, is over, which is the only one in
    /// a list.
    pub(in super::super) fn cell_at(&self, x: f64, width: f64, direction: Direction) -> usize {
        let columns = self.source.columns();
        // The rows' own room: what the scroll bar and the index leave, at
        // the start edge.
        let room = (width - self.track - self.index_room()).max(1.0);
        let from_start = match direction {
            Direction::LeftToRight => x,
            Direction::RightToLeft => width - x,
        };
        let cell = (from_start.max(0.0) / room * columns as f64) as usize;
        cell.min(columns.saturating_sub(1))
    }

    /// Where the keyboard's cell is in its row, which is at `row` in the
    /// list: the row's equal columns, counted from its start. The whole row
    /// where a row holds one item.
    pub(in super::super) fn cell_rect(&self, row: Rect, direction: Direction) -> Rect {
        let columns = self.source.columns();
        let Some(Entry::Item(at)) = self.keyboard_entry().filter(|_| columns > 1) else {
            return row;
        };
        let Some(snapshot) = &self.snapshot else { return row };
        let first = self.source.item_of(snapshot, at, 0);
        let cell = self.source.item_of(snapshot, at, self.cell) - first;
        let width = row.width() / columns as f64;
        let left = match direction {
            Direction::LeftToRight => row.left() + width * cell as f64,
            Direction::RightToLeft => row.right() - width * (cell + 1) as f64,
        };
        Rect::new(Point::new(left, row.top()), Size::new(width, row.height()))
    }

    /// The child of the keyboard's row that the reader's focus is on, as
    /// the cell the keyboard is on, within the row.
    pub(in super::super) fn focused_cell(&self) -> Option<usize> {
        let (Some(Entry::Item(at)), Some(snapshot)) = (self.keyboard_entry(), &self.snapshot)
        else {
            return None;
        };
        (self.source.columns() > 1).then(|| {
            self.source.item_of(snapshot, at, self.cell) - self.source.item_of(snapshot, at, 0)
        })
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
        let columns = self.source.columns();
        let Some(Entry::Item(row)) = self.keyboard_entry().filter(|_| columns > 1) else {
            return None;
        };
        let held = key.modifiers();
        let forward = match key.key() {
            Key::Named(Named::Right) => cx.direction() == Direction::LeftToRight,
            Key::Named(Named::Left) => cx.direction() == Direction::RightToLeft,
            _ => return None,
        };
        if held.alt || held.logo {
            return None;
        }
        let snapshot = self.snapshot.as_ref()?;
        let (first, last) = (
            self.source.item_of(snapshot, row, 0),
            self.source.item_of(snapshot, row, columns - 1),
        );
        let item = self.item_at(row);
        let next = if forward { (item + 1).min(last) } else { item.saturating_sub(1).max(first) };
        if next == item {
            return Some(Handled::Yes);
        }
        self.cell = next - first;
        if !held.control {
            let gesture = if held.shift { Gesture::Extend(next) } else { Gesture::Only(next) };
            self.select(cx, gesture);
        }
        cx.relayout();
        Some(Handled::Yes)
    }
}
