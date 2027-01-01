// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a list's rows are, in the list's own space and in the widget.
//!
//! The list reckons as if its rows ran down the view from the side that
//! reading starts at: how far down is `y`, and how far across from that
//! side is `x`. Its offset, its entries, its view's size and a frame drawn
//! in it are all in that space. In a language read right to left the widget
//! has it mirrored, and a grid whose columns stand side by side and scroll
//! sideways (`grid/sideways.rs`) has it turned as well, since what the list
//! takes for a row is a column there. This turns the pointer's places into
//! the list's space, and the list's places into the widget's; nothing else
//! needs to know how the two lie. When a press lands on the wrong item in
//! one direction of reading or one way of scrolling alone, look here.

use crate::layout::{Point, Rect, Size, Vector};
use crate::window_tree::env::Direction;

use super::widget::ListWidget;

impl ListWidget {
    /// `point` of the widget in the list's space.
    pub(super) fn read_from_start(&self, point: Point) -> Point {
        let mirrored = self.direction == Direction::RightToLeft;
        let width = self.outer().width;
        let x = if mirrored { width - point.x } else { point.x };
        if self.sideways.on { Point::new(point.y, x) } else { Point::new(x, point.y) }
    }

    /// Where `area` of the list's space is in the widget.
    pub(super) fn placed(&self, area: Rect) -> Rect {
        let mut place = self.unmirrored(area);
        if self.direction == Direction::RightToLeft {
            place.origin.x = self.outer().width - place.right();
        }
        place
    }

    /// Where `area` of the list's space is in a left-to-right widget, as a
    /// layout places it: the window tree mirrors that by itself.
    pub(super) fn unmirrored(&self, area: Rect) -> Rect {
        if self.sideways.on { turned(area) } else { area }
    }

    /// `area` of the widget in the list's space.
    pub(super) fn area_from_start(&self, mut area: Rect) -> Rect {
        if self.direction == Direction::RightToLeft {
            area.origin.x = self.outer().width - area.right();
        }
        if self.sideways.on { turned(area) } else { area }
    }

    /// The widget's size, which the list has as its view's.
    pub(super) fn outer(&self) -> Size {
        let Size { width, height } = self.viewport;
        if self.sideways.on {
            Size::new(height, width)
        } else {
            Size::new(width, height + self.wide.track)
        }
    }

    /// `by` along the way the list scrolls, as a move of the widget's
    /// content away from where it starts.
    pub(super) fn scroll_vector(&self, by: f64) -> Vector {
        if self.sideways.on { Vector::new(by, 0.0) } else { Vector::new(0.0, by) }
    }

    /// How far along the way the list scrolls `vector` goes.
    pub(super) fn along(&self, vector: Vector) -> f64 {
        if self.sideways.on { vector.x } else { vector.y }
    }

    /// Where the entry at index `at` shows, without the room after it, in
    /// the list's space.
    pub(super) fn entry_area(&self, at: usize) -> Rect {
        let top = self.entries.top(at) - self.offset;
        let height = (self.entries.height(at) - self.sideways.after).max(0.0);
        Rect::new(Point::new(self.inset, top), Size::new(self.rows_width(), height))
    }

    /// How long everything the list scrolls is, with the room around it.
    pub(super) fn content_length(&self) -> f64 {
        // No room is left after the last of the columns.
        (self.entries.total() - self.sideways.after).max(0.0)
    }
}

/// `area` with its two axes for each other.
fn turned(area: Rect) -> Rect {
    Rect::new(Point::new(area.top(), area.left()), Size::new(area.height(), area.width()))
}
