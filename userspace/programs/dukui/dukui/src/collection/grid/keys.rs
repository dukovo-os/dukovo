// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a grid list's widget does with the cell the person points at or
//! moves to: the pointer's place across a row names a cell, and the arrows
//! move between the cells, selecting as those of a list do (section 13.1 of
//! the design).

use dukui_platform::{Key, Modifiers, Named};

use crate::layout::{Point, Rect, Size};
use crate::widget::{EventCx, Handled, KeyEvent};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::input::Step;
use super::super::source::Gesture;
use super::super::widget::ListWidget;
use super::{Across, Grid, GridFlow};

impl ListWidget {
    /// The cells of the grid's row `row`: as its section has them, where that
    /// has columns of its own.
    pub(in super::super) fn across(&self, row: usize) -> Across {
        match (self.source.grid(), &self.snapshot) {
            (Some(grid), Some(snapshot)) => grid.across(snapshot, row, &self.whole),
            _ => self.whole,
        }
    }

    /// The entry at `point` of the widget, and in a grid the cell of its
    /// row; none where no row is, as below the last, between two cells or
    /// over the scroll bar.
    pub(in super::super) fn under(&self, point: Point) -> Option<(Entry, usize)> {
        let at = self.read_from_start(point);
        let entry = self.entry_at(at.y)?;
        let from_start = at.x - self.inset;
        if !(0.0..self.rows_width()).contains(&from_start) {
            return None;
        }
        let (Entry::Item(row), Some(grid), Some(snapshot)) =
            (entry, self.source.grid(), &self.snapshot)
        else {
            return Some((entry, 0));
        };
        let cell = self.across(row).at(from_start)?;
        let there = cell < grid.held(snapshot, row) && !self.in_gap_under(row, at.y + self.offset);
        there.then_some((entry, cell))
    }

    /// Where the cell `cell` of the grid's row `row` is, which is at `place`
    /// in the widget. The whole row in a list.
    pub(in super::super) fn cell_place(&self, place: Rect, row: usize, cell: usize) -> Rect {
        if self.source.grid().is_none() {
            return place;
        }
        let across = self.across(row);
        let start = across.start(cell);
        if self.sideways.on {
            let size = Size::new(place.width(), across.width);
            return Rect::new(Point::new(place.left(), place.top() + start), size);
        }
        let left = match self.direction {
            Direction::LeftToRight => place.left() + start,
            Direction::RightToLeft => place.right() - start - across.width,
        };
        let height = (place.height() - across.gap).max(0.0);
        Rect::new(Point::new(left, place.top()), Size::new(across.width, height))
    }

    /// Where the item of the row `row` in its cell `cell` is in the widget.
    pub(in super::super) fn item_place(&self, row: usize, cell: usize) -> Option<Rect> {
        let at = self.entries.index_of(Entry::Item(row))?;
        Some(self.cell_place(self.placed(self.entry_area(at)), row, cell))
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

    /// What an arrow does in a grid beside moving to the row above or below:
    /// it goes to the next item along the row for Right or Left, which are
    /// the other way round where text runs from the right. Where the items
    /// run down, Up and Down follow them from one column into the next, and
    /// in a grid that scrolls sideways Right and Left go to the column
    /// beside. With Alt they move the items chosen as far, in a grid that
    /// reorders. Returns none for a list and for what the list's own keys do.
    pub(in super::super) fn grid_key(
        &mut self,
        cx: &mut EventCx<'_>,
        key: &KeyEvent,
    ) -> Option<Handled> {
        let runs_down = self.source.grid()?.shape().flow == GridFlow::Down;
        let held = key.modifiers();
        let (along_text, on) = match key.key() {
            Key::Named(Named::Right) => (true, cx.direction() == Direction::LeftToRight),
            Key::Named(Named::Left) => (true, cx.direction() == Direction::RightToLeft),
            Key::Named(Named::Down) => (false, true),
            Key::Named(Named::Up) => (false, false),
            _ => return None,
        };
        if held.logo {
            return None;
        }
        if self.cursor.is_none() && along_text && !held.alt {
            return Some(self.step(cx, Step::First, held));
        }
        let Some(Entry::Item(row)) = self.keyboard_entry() else { return None };
        let item = self.item_at(row);
        // Items one after another stand along the text, or down a column.
        let next = along_text != runs_down;
        if held.alt {
            self.source.reorders()?;
            return Some(self.reorder(cx, !on, if next { 1 } else { self.line_of(row) }));
        }
        match (runs_down, along_text) {
            (false, false) => None,
            (true, false) => Some(self.go_along_column(cx, item, on, held)),
            (_, true) => {
                let beside = self.item_beside(row, item, on);
                Some(beside.map_or(Handled::Yes, |beside| self.go_to_item(cx, beside, held)))
            }
        }
    }

    /// How many items on from one in the row `row` the one in the next line
    /// is: in the row below, or where the items run down in the column
    /// beside.
    fn line_of(&self, row: usize) -> usize {
        if self.sideways.on || self.source.grid().is_none_or(|it| it.shape().flow != GridFlow::Down)
        {
            return self.across(row).count;
        }
        match self.entries.section_of(row) {
            Some(section) => self.entries.section_items(section).len(),
            None => self.entries.items(),
        }
    }

    /// The item beside `item`, which is in the row `row`: the next one, or
    /// the one before it, of its row, or in a grid that scrolls sideways of
    /// the next column.
    fn item_beside(&self, row: usize, item: usize, on: bool) -> Option<usize> {
        let (snapshot, grid) = (self.snapshot.as_ref()?, self.source.grid()?);
        let cell = grid.cell_of(snapshot, item);
        let moved = |at: usize, count: usize| {
            let to = if on { at + 1 } else { at.checked_sub(1)? };
            (to < count).then_some(to)
        };
        let (row, cell) = if self.sideways.on {
            (moved(row, self.entries.items())?, cell)
        } else {
            (row, moved(cell, grid.held(snapshot, row))?)
        };
        Some(self.source.item_of(snapshot, row, cell))
    }

    /// Goes from `item` to the one under it, or over it, where the items run
    /// down: at the foot of a column to the top of the next, and at the end
    /// of a section to what comes after it.
    fn go_along_column(
        &mut self,
        cx: &mut EventCx<'_>,
        item: usize,
        on: bool,
        held: Modifiers,
    ) -> Handled {
        let beside = self.items_beside(item);
        let to = if on { Some(item + 1) } else { item.checked_sub(1) };
        if let Some(to) = to.filter(|to| beside.contains(to)) {
            return self.go_to_item(cx, to, held);
        }
        let Some(section) = self.section_of_item(item) else { return Handled::Yes };
        let rows = self.entries.section_items(section);
        let (edge, step) =
            if on { (rows.end - 1, Step::On(1)) } else { (rows.start, Step::Back(1)) };
        self.step_from(cx, self.entries.index_of(Entry::Item(edge)), step, held)
    }

    /// Puts the keyboard on `item`, and selects it as an arrow does with the
    /// modifiers `held`.
    pub(in super::super) fn go_to_item(
        &mut self,
        cx: &mut EventCx<'_>,
        item: usize,
        held: Modifiers,
    ) -> Handled {
        let Some(entry) = self.put_cursor(item) else { return Handled::No };
        self.bring_into_sight(entry);
        if !held.control {
            let gesture = if held.shift { Gesture::Extend(item) } else { Gesture::Only(item) };
            self.select(cx, gesture);
        }
        cx.relayout();
        Handled::Yes
    }

    /// Puts the keyboard on `entry`, which is above or below where it is. In
    /// a grid it keeps its place along the rows, also where a section has
    /// cells of another width than the one it comes from.
    pub(in super::super) fn go_to_entry(&mut self, entry: Entry) {
        let from = match self.cursor {
            Some(Entry::Item(row)) => Some(self.across(row)),
            Some(Entry::Header(_)) => self.left.take(),
            None => None,
        };
        match (entry, from) {
            (Entry::Header(_), _) => self.left = from,
            (Entry::Item(row), Some(from)) => {
                let across = self.across(row);
                if across != from {
                    self.cell = across.along(&from, self.cell);
                }
            }
            (Entry::Item(_), None) => {}
        }
        self.cursor = Some(entry);
    }

    /// The row `entry` that `step` went to in a grid, with the keyboard on
    /// the item of it that the step means: the first or the last there is,
    /// or of a section, where the step left the one beside it.
    pub(in super::super) fn step_lands(&mut self, entry: Entry, step: Step) -> Entry {
        let runs_down = |grid: &dyn Grid| grid.shape().flow == GridFlow::Down;
        let (Entry::Item(row), Some(grid)) = (entry, self.source.grid()) else { return entry };
        let last = match step {
            Step::First => false,
            Step::Last => true,
            Step::On(1) if runs_down(grid) => false,
            Step::Back(1) if runs_down(grid) => true,
            Step::On(_) | Step::Back(_) => return entry,
        };
        let items = self.items_beside(self.item_at(row));
        let item = if last { items.end.saturating_sub(1) } else { items.start };
        self.put_cursor(item).unwrap_or(entry)
    }
}
