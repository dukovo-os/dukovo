// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A part as high as another one would be.

use dukui::layout::{Children, Constraints, Layout, Point, Rect, Size, layout};
use dukui::prelude::*;

/// `list` as high as `row` is and no higher, however large the letters are:
/// a list takes all the height there is, for the rows to come. `row` does
/// not show.
pub fn high_as<C>(row: impl IntoElement<C>, list: impl IntoElement<C>) -> Element<C> {
    layout(HighAs, [row.into_element(), list.into_element()])
}

struct HighAs;

impl Layout for HighAs {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let row = children.measure(0, Constraints { min: Size::new(0.0, 0.0), max: room.max });
        let size = Size::new(room.max.width, row.height);
        children.measure(1, Constraints { min: size, max: size })
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        children.place(1, Point::new(0.0, 0.0), bounds.size);
    }
}
