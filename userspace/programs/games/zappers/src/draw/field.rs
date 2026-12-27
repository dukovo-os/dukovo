// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the field lies in a view: as large as it goes in its shape, in the
//! middle, with the sky round it.

use dukui::FieldFit;
use dukui::layout::{Point, Rect, Size};

use super::pen::Grain;
use crate::rules::seen::Moving;
use crate::rules::{HEIGHT, Place, WIDTH};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Field {
    pub(crate) view: Size,
    fit: FieldFit,
    scale: f64,
}

impl Field {
    pub(crate) fn new(view: Size, scale: f64) -> Field {
        let units = |length: i32| f64::from(length) / f64::from(Place::UNIT);
        let fit = FieldFit::inside(Size::new(units(WIDTH), units(HEIGHT)), view);
        Field { view, fit, scale }
    }

    /// The field's rectangle in the view.
    pub(crate) fn place(&self) -> Rect {
        self.fit.place()
    }

    /// What shows of the things in the field: its width, on whole pixels, and
    /// all of the view's height.
    pub(super) fn within(&self) -> Rect {
        let clip = self.fit.clip(self.scale);
        Rect::new(Point::new(clip.origin.x, 0.0), Size::new(clip.size.width, self.view.height))
    }

    /// The logical pixels a unit is.
    pub(crate) fn unit(&self) -> f64 {
        self.fit.unit()
    }

    pub(super) fn grain(&self) -> Grain {
        // A view that shows nothing still has sprites, of no size to see.
        Grain { unit: self.unit().max(0.01), scale: self.scale }
    }

    /// Where a place of the rules lies in the view.
    pub(crate) fn at(&self, place: Place) -> Point {
        let unit = f64::from(Place::UNIT);
        self.fit.to_view(Point::new(f64::from(place.x) / unit, f64::from(place.y) / unit))
    }

    /// Where something is `part` of the way between its last two places.
    pub(crate) fn between(&self, moving: Moving, part: f64) -> Point {
        let (from, to) = (self.at(moving.before), self.at(moving.place));
        Point::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part)
    }

    /// The place of the rules under the view's `point`, held to what a place
    /// may be.
    pub(crate) fn place_at(&self, point: Point) -> Place {
        let of = self.fit.to_field(point);
        let whole = |units: f64| (units.clamp(-1000.0, 2000.0) * f64::from(Place::UNIT)) as i32;
        Place { x: whole(of.x), y: whole(of.y) }
    }

    /// What tells its size from another in a key.
    pub(crate) fn key(&self) -> [u64; 3] {
        [self.view.width, self.view.height, self.scale].map(f64::to_bits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_keeps_its_shape_in_the_middle_and_a_place_comes_back_from_it() {
        for (width, height) in [(924.0, 578.0), (314.0, 240.0), (300.0, 900.0), (1920.0, 1036.0)] {
            let field = Field::new(Size::new(width, height), 1.0);
            let place = field.place();
            assert!((place.size.width / place.size.height - 0.75).abs() < 1.0e-9);
            assert!((place.origin.x * 2.0 + place.size.width - width).abs() < 1.0e-9);
            let ship = Place::units(240, 580);
            let back = field.place_at(field.at(ship));
            assert!((back.x - ship.x).abs() <= 1 && (back.y - ship.y).abs() <= 1);
        }
    }

    #[test]
    fn a_view_of_no_size_shows_nothing_and_harms_nothing() {
        let field = Field::new(Size::new(0.0, 0.0), 1.0);
        assert!(field.grain().unit > 0.0);
        let _somewhere = field.place_at(Point::new(5.0, 5.0));
    }
}
