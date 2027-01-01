// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the field lies in a view: its places in the view's pixels, and the
//! way back for the pointer.

use dukui::FieldFit;
use dukui::layout::{Point, Rect, Size};

use crate::rules::field::{BRICK_HEIGHT, BRICK_WIDTH, HEIGHT, UNIT, WIDTH, corner};
use crate::walls::Cell;

/// The field, as large as it goes in the middle of a view, or of what is
/// under the strip where that stands on the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Field {
    pub(crate) view: Size,
    /// The device pixels of a logical one.
    pub(crate) scale: f64,
    fit: FieldFit,
}

impl Field {
    /// The field in a `view` whose topmost `above` something else has.
    pub(crate) fn new(view: Size, above: f64, scale: f64) -> Field {
        let below = Size::new(view.width, view.height - above);
        let fit = FieldFit::inside(Size::new(WIDTH.into(), HEIGHT.into()), below).lowered(above);
        Field { view, scale, fit }
    }

    /// What tells it from another in a key.
    pub(crate) fn key(&self) -> [u64; 4] {
        [self.view.width, self.view.height, self.place().origin.y, self.scale].map(f64::to_bits)
    }

    /// The pixels of one of the field's own lengths.
    pub(crate) fn unit(&self) -> f64 {
        self.fit.unit()
    }

    /// The field's rectangle.
    pub(crate) fn place(&self) -> Rect {
        self.fit.place()
    }

    /// Where a point of the field lies.
    pub(crate) fn at(&self, point: Point) -> Point {
        self.fit.to_view(point)
    }

    /// How far to the right the view's `point` lies on the field, in the
    /// rules' units; beside the field, at its edge.
    pub(crate) fn across(&self, point: Point) -> i32 {
        let x = self.fit.to_field(point).x.clamp(0.0, WIDTH.into());
        (x * f64::from(UNIT)) as i32
    }

    fn whole(&self, length: f64) -> f64 {
        (length * self.scale).round() / self.scale
    }

    /// The size of a brick, a whole number of device pixels each way so that
    /// all of them look alike.
    pub(crate) fn brick(&self) -> Size {
        let whole = |length: i32| {
            (f64::from(length) * self.unit() * self.scale).floor().max(1.0) / self.scale
        };
        Size::new(whole(BRICK_WIDTH), whole(BRICK_HEIGHT))
    }

    /// The top left corner of the brick at `cell`, on a device pixel.
    pub(crate) fn corner(&self, cell: Cell) -> Point {
        let (x, y) = corner(cell);
        let at = self.at(Point::new(x.into(), y.into()));
        Point::new(self.whole(at.x), self.whole(at.y))
    }
}

/// A place of the rules in the field's own lengths.
pub(crate) fn placed(point: crate::rules::Point) -> Point {
    Point::new(length(point.x), length(point.y))
}

/// A length of the rules in the field's own.
pub(crate) fn length(units: i32) -> f64 {
    f64::from(units) / f64::from(UNIT)
}
