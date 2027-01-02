// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check boxes that put items in the selection with no key held
//! (`Selecting::check_boxes`).
//!
//! A list's, a table's or a tree's rows leave room for theirs at the start
//! (`row.rs`), so that nothing moves when one shows, and so do a grid's
//! cells that what they show fills, as a name beside its icon does
//! (`grid/cells.rs`). Where a cell shows its item in the middle, as an icon
//! over its name, the box is over the start corner of the cell. One shows
//! on the item under the pointer and on those selected, and on every item
//! once a finger has touched the collection, which has no other way to
//! select many. The reader hears whether an item is selected without them.
//!
//! Where check boxes alone select (`Selecting::by_check_boxes`), all items
//! have theirs at any time, and [`ListWidget::by_checks`] turns what a press
//! or a key asks of the selection elsewhere into what it does there.

use std::ops::Range;

use dukui_render::geometry::RoundedRect;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use crate::controls::{CHECK_BOX, CHECK_DIM, paint_check_box, paint_tick_box};
use crate::element::Act;
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::widget::PaintCx;
use crate::window_tree::env::Direction;

use super::choice::{Choice, Join};
use super::entries::Entry;
use super::row::HEADER_ARROW;
use super::selecting::CheckBoxes;
use super::source::{Folds, Gesture, Selects, Snapshot};
use super::widget::ListWidget;

/// The room that a row leaves at its start for its check box.
pub(super) const CHECK_ROOM: f64 = 26.0;

/// How much of it is before the box.
const BEFORE: f64 = 8.0;

/// How far a check box over the corner of a cell is from it.
const CORNER: f64 = 5.0;

/// How large the place is where a press is on such a check box.
const CORNER_PLACE: f64 = 24.0;

impl ListWidget {
    /// Whether the items have check boxes.
    fn has_checks(&self) -> bool {
        let has = match self.source.selecting().check_boxes {
            CheckBoxes::None => false,
            CheckBoxes::ForFingers => self.fingers,
            CheckBoxes::Shown | CheckBoxes::Alone => true,
        };
        has && self.source.selects() == Selects::Many && !self.has_ticks()
    }

    /// Whether the check boxes alone change the selection.
    pub(super) fn checks_alone(&self) -> bool {
        self.source.selecting().check_boxes == CheckBoxes::Alone
            && self.source.selects() == Selects::Many
    }

    /// The change that `gesture` makes where check boxes alone select, if it
    /// makes one.
    pub(super) fn by_checks(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        match gesture {
            // The arrows, a secondary press and one on the empty part.
            Gesture::Only(_) | Gesture::Nothing => None,
            Gesture::Extend(index) => {
                let anchor = self.source.anchor(snapshot).unwrap_or(index);
                let is_in = self.source.item_selected(snapshot, anchor);
                let items = anchor.min(index)..anchor.max(index) + 1;
                self.check(snapshot, &items, is_in, anchor)
            }
            _ => self.source.select(snapshot, gesture),
        }
    }

    /// Puts `items` in the selection, or takes them out if all are in.
    pub(super) fn check_section(&self, snapshot: &Snapshot, items: &Range<usize>) -> Option<Act> {
        let mut each = items.clone();
        let puts_in = each.any(|item| !self.source.item_selected(snapshot, item));
        self.check(snapshot, items, puts_in, items.start)
    }

    fn check(
        &self,
        snapshot: &Snapshot,
        items: &Range<usize>,
        puts_in: bool,
        anchor: usize,
    ) -> Option<Act> {
        let before = self.source.selection()?;
        let join = if puts_in { Join::Add } else { Join::Without };
        let choice = Choice {
            items: std::slice::from_ref(items),
            beside: Some((&*before, join)),
            anchor: Some(anchor),
        };
        self.source.choose(snapshot, &choice)
    }

    /// The room that each row leaves at its start for its check box.
    pub(crate) fn check_room(&self) -> f64 {
        let boxes = self.has_ticks() || (self.has_checks() && self.source.grid().is_none());
        if boxes { CHECK_ROOM } else { 0.0 }
    }

    /// Has the cells of a grid leave the room for their check boxes, as the
    /// host describes them next, if they have any.
    pub(super) fn note_checks(&self) {
        if let Some(grid) = self.source.grid() {
            grid.leave_check_room(self.has_checks());
        }
    }

    /// Whether the check boxes are over the corners of the cells of a grid's
    /// row `row`.
    fn checks_in_corners(&self, row: usize) -> bool {
        match (self.source.grid(), &self.snapshot) {
            (Some(grid), Some(snapshot)) => !grid.cells_fill(snapshot, row),
            _ => false,
        }
    }

    /// Where a press is on the check box of the item whose place in the row
    /// `row` is `item`: all of the room at its start, or its corner.
    fn check_place(&self, row: usize, item: Rect) -> Rect {
        let size = if self.checks_in_corners(row) {
            Size::new(CORNER_PLACE, CORNER_PLACE)
        } else {
            Size::new(CHECK_ROOM, item.height())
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
                .is_some_and(|item| self.check_place(row, item).contains(point))
    }

    /// Where a press is on the tick box of `entry`, which the child at
    /// `place` shows: after the arrow of a header that folds.
    fn tick_place(&self, entry: Entry, place: Rect) -> Rect {
        let before = match entry {
            Entry::Header(_) if !matches!(self.source.folds(), Folds::Never) => HEADER_ARROW,
            _ => 0.0,
        };
        let size = Size::new(CHECK_ROOM, place.height());
        let left = match self.direction {
            Direction::LeftToRight => place.left() + before,
            Direction::RightToLeft => place.right() - before - size.width,
        };
        Rect::new(Point::new(left, place.top()), size)
    }

    /// Whether `point` is on the tick box of `entry`.
    pub(super) fn on_tick(&self, point: Point, entry: Entry) -> bool {
        // Which row the point is in is the caller's to know, as a header
        // that stays at the top is not where its place in the items is.
        let Some(at) = self.entries.index_of(entry).filter(|_| self.has_ticks()) else {
            return false;
        };
        let room = self.tick_place(entry, self.placed(self.entry_area(at)));
        (room.left()..room.right()).contains(&point.x)
    }

    /// Draws the tick box of the row or the header at `place`.
    fn paint_tick(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, entry: Entry, place: Rect) {
        let room = self.tick_place(entry, place);
        let left = match self.direction {
            Direction::LeftToRight => room.left() + BEFORE,
            Direction::RightToLeft => room.right() - BEFORE - CHECK_BOX,
        };
        let top = room.top() + ((room.height() - CHECK_BOX) / 2.0).round();
        let square = Rect::new(Point::new(left, top), Size::new(CHECK_BOX, CHECK_BOX));
        let hovered = self.pointer.is_some_and(|at| room.contains(at));
        let available = self.tick_refusal().is_none();
        let dim = if available { 1.0 } else { CHECK_DIM };
        painter.opacity(dim, |painter| {
            paint_tick_box(cx, painter, square, self.tick_state(entry), (hovered, available));
        });
        // A ticked box is the color of a selected row where contrast is
        // high, so it gets an edge there.
        let selected = matches!((entry, &self.snapshot), (Entry::Item(row), Some(held))
            if self.source.selected(held, row));
        if selected && cx.high_contrast() {
            let edge = RoundedRect::new(square.inset(0.5), cx.token_size("corner.field"));
            painter.stroke(&edge, cx.color(Token::OnAccent), &StrokeStyle::new(1.0));
        }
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
        if self.has_ticks() {
            if let Some(entry) = self.shown.get(child) {
                self.paint_tick(cx, painter, *entry, place);
            }
            return;
        }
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
            if !(chosen || hovered || self.fingers || self.checks_alone()) {
                continue;
            }
            let room = self.check_place(*row, self.cell_place(place, *row, cell));
            let side = CHECK_BOX;
            let (down, from_start) = if self.checks_in_corners(*row) {
                (CORNER, CORNER)
            } else {
                (((room.height() - side) / 2.0).round(), BEFORE)
            };
            let top = room.top() + down;
            let left = match self.direction {
                Direction::LeftToRight => room.left() + from_start,
                Direction::RightToLeft => room.right() - from_start - side,
            };
            let place = Rect::new(Point::new(left, top), Size::new(side, side));
            paint_check_box(cx, painter, place, (chosen, hovered));
        }
    }
}
