// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Room around a part that is not the same on each side.

use dukui::layout::{Children, Constraints, Layout, Point, Rect, Size, layout};
use dukui::prelude::*;

/// Room on each side, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inset {
    /// Above.
    pub top: f64,
    /// Where a line of text ends.
    pub end: f64,
    /// Below.
    pub bottom: f64,
    /// Where a line of text begins.
    pub start: f64,
}

impl Inset {
    /// `across` above and below, and `along` at both ends of the line.
    #[must_use]
    pub fn of(across: f64, along: f64) -> Inset {
        Inset { top: across, end: along, bottom: across, start: along }
    }

    /// `child` with this room around it.
    pub fn around<C>(self, child: impl IntoElement<C>) -> Element<C> {
        layout(self, [child.into_element()])
    }

    fn all(self) -> Size {
        Size::new(self.start + self.end, self.top + self.bottom)
    }
}

impl Layout for Inset {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let around = self.all();
        let less = |size: Size| {
            Size::new((size.width - around.width).max(0.0), (size.height - around.height).max(0.0))
        };
        let child = children.measure(0, Constraints { min: less(room.min), max: less(room.max) });
        Size::new(child.width + around.width, child.height + around.height)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let around = self.all();
        let size = Size::new(
            (bounds.width() - around.width).max(0.0),
            (bounds.height() - around.height).max(0.0),
        );
        children.place(0, Point::new(self.start, self.top), size);
    }
}
