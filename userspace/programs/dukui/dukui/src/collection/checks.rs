// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check boxes that put items in the selection with no key held
//! (`Selecting::check_boxes`).
//!
//! A list's, a table's or a tree's rows leave room for theirs at the start
//! (`row.rs`), so that nothing moves when one shows; a grid's is over the
//! start corner of its cell. One shows on the item under the pointer and on
//! those selected, and on every item once a finger has touched the
//! collection, which has no other way to select many. The reader hears
//! whether an item is selected without them.

use crate::controls::{CHECK_BOX, paint_check_box};
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::widget::PaintCx;
use crate::window_tree::env::Direction;

use super::entries::Entry;
use super::selecting::CheckBoxes;
use super::source::Selects;
use super::widget::ListWidget;

/// The room that a row leaves at its start for its check box.
pub(super) const CHECK_ROOM: f64 = 26.0;

/// How far a grid's check box is from the corner of its cell.
const CORNER: f64 = 5.0;

/// How large the place is where a press is on a grid's check box.
const CORNER_PLACE: f64 = 24.0;

impl ListWidget {
    /// Whether the items have check boxes.
    fn has_checks(&self) -> bool {
        let has = match self.source.selecting().check_boxes {
            CheckBoxes::None => false,
            CheckBoxes::ForFingers => self.fingers,
            CheckBoxes::Shown => true,
        };
        has && self.source.selects() == Selects::Many
    }

    /// The room that each row leaves at its start for its check box.
    pub(crate) fn check_room(&self) -> f64 {
        if self.has_checks() && self.source.grid().is_none() { CHECK_ROOM } else { 0.0 }
    }

    /// Where a press is on the check box of the item whose place is `item`:
    /// all of the room before a row, and the corner of a grid's cell.
    fn check_place(&self, item: Rect) -> Rect {
        let size = match self.source.grid() {
            Some(_) => Size::new(CORNER_PLACE, CORNER_PLACE),
            None => Size::new(CHECK_ROOM, item.height()),
        };
        let left = match self.direction {
            Direction::LeftToRight => item.left(),
            Direction::RightToLeft => item.right() - size.width,
        };
        Rect::new(Point::new(left, item.top()), size)
    }

    /// Whether `point` is on the check box of the row `row`, or of the cell
    /// of it that the keyboard is on.
    pub(super) fn on_check(&self, point: Point, row: usize) -> bool {
        self.has_checks()
            && self
                .item_place(row, self.cell)
                .is_some_and(|item| self.check_place(item).contains(point))
    }

    /// Draws the check boxes of the row or the cells that the child `child`
    /// shows at `place`.
    pub(super) fn paint_checks(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        child: usize,
        place: Rect,
    ) {
        let (Some(Entry::Item(row)), Some(snapshot)) = (self.shown.get(child), &self.snapshot)
        else {
            return;
        };
        if !self.has_checks() {
            return;
        }
        let cells = self.source.grid().map_or(1, |grid| grid.held(snapshot, *row));
        for cell in 0..cells {
            let item = self.source.item_of(snapshot, *row, cell);
            let chosen = self.source.item_selected(snapshot, item);
            let hovered = self.hovered == Some((Entry::Item(*row), cell));
            if !(chosen || hovered || self.fingers) {
                continue;
            }
            let room = self.check_place(self.cell_place(place, cell));
            let side = CHECK_BOX;
            let top = match self.source.grid() {
                Some(_) => room.top() + CORNER,
                None => room.top() + ((room.height() - side) / 2.0).round(),
            };
            let from_start = if self.source.grid().is_some() { CORNER } else { 8.0 };
            let left = match self.direction {
                Direction::LeftToRight => room.left() + from_start,
                Direction::RightToLeft => room.right() - from_start - side,
            };
            let place = Rect::new(Point::new(left, top), Size::new(side, side));
            paint_check_box(cx, painter, place, (chosen, hovered));
        }
    }
}
