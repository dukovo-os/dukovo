// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.height_of(other)`: a part as high as another one would be.

use super::custom::two;
use super::{Children, Constraints, Layout, Point, Rect, Size};
use crate::element::Element;

/// `part` as high as `other` is and no higher. `other` is measured and does
/// not show.
#[track_caller]
pub(crate) fn high_as<C>(other: Element<C>, part: Element<C>) -> Element<C> {
    two(HighAs, [other, part])
}

pub(super) struct HighAs;

impl Layout for HighAs {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let other = children.measure(0, Constraints::loose(room.max));
        let least = Size::new(room.min.width, other.height);
        let most = Size::new(room.max.width, other.height);
        children.measure(1, Constraints { min: least, max: most })
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        children.place(1, Point::new(0.0, 0.0), bounds.size);
    }
}
