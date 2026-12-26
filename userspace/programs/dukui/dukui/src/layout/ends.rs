// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `row_ends(start, end)`: something at the start of a line and something at
//! its end, which goes beneath when the line has no room for both. With large
//! text the choices at the foot of a dialog are then read whole, and its
//! buttons stay as wide as their words.

use super::custom::two;
use super::{Children, Constraints, Layout, Point, Rect, Size, Space};
use crate::IntoElement;
use crate::element::Element;

/// Puts `start` where a line begins and `end` where it ends, across the whole
/// width, each as large as it is by itself. Where the width has no room for
/// both, `end` goes beneath, still at the end. In a `row!` with a `spacer()`
/// the two would shorten instead.
#[track_caller]
pub fn row_ends<C>(start: impl IntoElement<C>, end: impl IntoElement<C>) -> Element<C> {
    two(Ends, [start.into_element(), end.into_element()])
}

pub(super) struct Ends;

/// How large both children are by themselves, and the room between them.
fn measured(width: f64, children: &mut Children<'_>) -> (Size, Size, f64) {
    let room = Constraints::loose(Size::new(width, f64::INFINITY));
    (children.measure(0, room), children.measure(1, room), children.space(Space::Related))
}

impl Layout for Ends {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let width = room.max.width;
        let (start, end, gap) = measured(width, children);
        let both = start.width + gap + end.width;
        if both <= width {
            // A room with no end of its own has nothing to fill.
            let width = if width.is_finite() { width } else { both };
            return Size::new(width, start.height.max(end.height));
        }
        Size::new(width, start.height + gap + end.height)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let width = bounds.width();
        let (start, end, gap) = measured(width, children);
        let at_end = (width - end.width).max(0.0);
        let (above, below) = if start.width + gap + end.width <= width {
            let middle = |size: Size| (bounds.height() - size.height) / 2.0;
            (middle(start), middle(end))
        } else {
            (0.0, start.height + gap)
        };
        children.place(0, Point::new(0.0, above), start);
        children.place(1, Point::new(at_end, below), end);
    }
}
