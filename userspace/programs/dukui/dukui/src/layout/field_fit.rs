// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FieldFit`]: where a field with units of its own, such as a game's board,
//! lies in a view. A canvas makes one from the size it is painted at, draws
//! the field through [`FieldFit::transform`] and takes the pointer back to the
//! field with [`FieldFit::to_field`], so drawing and pointer agree.
//!
//! An empty or endless field or view has nothing to show: its fit has a
//! unit of 0, holds no point and draws nothing, and every number it answers
//! is finite. When a board is missing, look at the size the view was given.

use super::{Point, Rect, Size, Vector};
use crate::render::Transform;

/// How close to a whole number of device pixels counts as that number: a
/// view's size times the scale can fall short of it by a rounding error.
const ROUNDING: f64 = 1e-6;

/// A field fitted into a view: how large a unit of the field is, and where
/// the field's top left corner lies. Both are in the view's logical pixels.
///
/// ```
/// use dukui::FieldFit;
/// use dukui::layout::{Point, Size};
///
/// let fit = FieldFit::inside(Size::new(100.0, 50.0), Size::new(400.0, 400.0));
/// assert_eq!(fit.unit(), 4.0);
/// assert_eq!(fit.to_view(Point::new(0.0, 0.0)), Point::new(0.0, 100.0));
/// assert_eq!(fit.to_field(Point::new(200.0, 200.0)), Point::new(50.0, 25.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldFit {
    field: Size,
    corner: Point,
    unit: f64,
}

impl FieldFit {
    /// The field as large as it goes in `view`, its shape kept, in the
    /// middle.
    #[must_use]
    pub fn inside(field: Size, view: Size) -> FieldFit {
        if !(shows(field) && shows(view)) {
            return FieldFit::nothing();
        }
        let unit = (view.width / field.width).min(view.height / field.height);
        let corner = Point::new(
            (view.width - field.width * unit) / 2.0,
            (view.height - field.height * unit) / 2.0,
        );
        FieldFit::of(field, corner, unit)
    }

    /// A field of `columns` by `rows` cells in the middle of `view`, where
    /// `scale` is the device pixels a logical pixel is (`cx.scale()`). Each
    /// cell is a whole number of device pixels wide and high, so that all
    /// cells look alike, and the field's corner is on a device pixel. A
    /// unit of the field is one cell.
    ///
    /// A cell is never less than a device pixel: a view too small for that
    /// shows the middle of the field.
    #[must_use]
    pub fn whole_cells(columns: u32, rows: u32, view: Size, scale: f64) -> FieldFit {
        let field = Size::new(f64::from(columns), f64::from(rows));
        if !(shows(field) && shows(view) && scale > 0.0 && scale.is_finite()) {
            return FieldFit::nothing();
        }
        let (width, height) = (view.width * scale, view.height * scale);
        let cell = (width / field.width).min(height / field.height);
        let cell = (cell + ROUNDING).floor().max(1.0);
        let start =
            |view: f64, cells: f64| ((view - cells * cell) / 2.0 + ROUNDING).floor() / scale;
        let corner = Point::new(start(width, field.width), start(height, field.height));
        FieldFit::of(field, corner, cell / scale)
    }

    /// The same field `by` further down in the view, as under a strip of
    /// values that stands on the picture itself: fit it into the view
    /// without the strip's height, then lower it by that height.
    ///
    /// ```
    /// use dukui::FieldFit;
    /// use dukui::layout::{Point, Size};
    ///
    /// let below = Size::new(400.0, 340.0);
    /// let fit = FieldFit::inside(Size::new(100.0, 50.0), below).lowered(60.0);
    /// assert_eq!(fit.to_view(Point::new(0.0, 0.0)), Point::new(0.0, 130.0));
    /// ```
    #[must_use]
    pub fn lowered(self, by: f64) -> FieldFit {
        FieldFit::of(self.field, self.corner + Vector::new(0.0, by), self.unit)
    }

    /// The fit, or the fit of nothing when a size or a scale is too large or
    /// too small for its numbers to stay finite.
    fn of(field: Size, corner: Point, unit: f64) -> FieldFit {
        if unit.is_normal() && corner.x.is_finite() && corner.y.is_finite() {
            FieldFit { field, corner, unit }
        } else {
            FieldFit::nothing()
        }
    }

    fn nothing() -> FieldFit {
        FieldFit { field: Size::default(), corner: Point::default(), unit: 0.0 }
    }

    /// Where the field's `point` lies in the view.
    #[must_use]
    pub fn to_view(&self, point: Point) -> Point {
        self.corner + Vector::new(point.x * self.unit, point.y * self.unit)
    }

    /// Where the view's `point` lies on the field, also outside of it; the
    /// field's corner when the fit shows nothing.
    #[must_use]
    pub fn to_field(&self, point: Point) -> Point {
        if self.unit == 0.0 {
            return Point::default();
        }
        let from_corner = point - self.corner;
        Point::new(from_corner.x / self.unit, from_corner.y / self.unit)
    }

    /// The field's rectangle in the view.
    #[must_use]
    pub fn place(&self) -> Rect {
        let size = Size::new(self.field.width * self.unit, self.field.height * self.unit);
        Rect { origin: self.corner, size }
    }

    /// The field's rectangle rounded out to whole device pixels, where
    /// `scale` is how many a logical pixel is, for
    /// [`Painter::clip`](crate::render::Painter::clip): a clip that cuts
    /// through pixels makes every sprite inside it cost several times as
    /// much.
    #[must_use]
    pub fn clip(&self, scale: f64) -> Rect {
        let place = self.place();
        if !(scale > 0.0 && scale.is_finite()) {
            return place;
        }
        let down = |at: f64| (at * scale + ROUNDING).floor() / scale;
        let up = |at: f64| (at * scale - ROUNDING).ceil() / scale;
        let origin = Point::new(down(place.origin.x), down(place.origin.y));
        let size = Size::new(up(place.right()) - origin.x, up(place.bottom()) - origin.y);
        Rect { origin, size }
    }

    /// The logical pixels a unit of the field is.
    #[must_use]
    pub fn unit(&self) -> f64 {
        self.unit
    }

    /// The transform for [`Painter::transform`](crate::render::Painter::transform),
    /// under which the field is drawn in its own units.
    #[must_use]
    pub fn transform(&self) -> Transform {
        let corner = Vector::new(self.corner.x, self.corner.y);
        Transform::scale(self.unit).then(&Transform::translate(corner))
    }

    /// Whether the view's `point` lies on the field: its left and top edges
    /// do, its right and bottom ones do not, so that
    /// [`to_field`](FieldFit::to_field) of such a point is within the field.
    #[must_use]
    pub fn holds(&self, point: Point) -> bool {
        let on = self.to_field(point);
        (0.0..self.field.width).contains(&on.x) && (0.0..self.field.height).contains(&on.y)
    }
}

/// Whether there is something of `size` to see: both sides finite and more
/// than 0.
fn shows(size: Size) -> bool {
    [size.width, size.height].iter().all(|side| *side > 0.0 && side.is_finite())
}

#[cfg(test)]
mod tests {
    use super::{FieldFit, Point, Rect, Size};
    use crate::Random;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { origin: Point::new(x, y), size: Size::new(width, height) }
    }

    fn near(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6
    }

    #[test]
    fn a_field_is_as_large_as_it_goes_and_in_the_middle() {
        let wide = FieldFit::inside(Size::new(20.0, 10.0), Size::new(400.0, 400.0));
        assert_eq!(wide.place(), rect(0.0, 100.0, 400.0, 200.0));
        let tall = FieldFit::inside(Size::new(10.0, 20.0), Size::new(400.0, 400.0));
        assert_eq!(tall.place(), rect(100.0, 0.0, 200.0, 400.0));
        assert_eq!(tall.unit(), 20.0);
    }

    #[test]
    fn a_clip_holds_the_field_and_its_sides_are_on_device_pixels() {
        for (view, scale) in [((924.0, 599.0), 1.0), ((313.0, 240.0), 1.25), ((300.0, 901.0), 2.0)]
        {
            let fit = FieldFit::inside(Size::new(480.0, 640.0), Size::new(view.0, view.1));
            let (place, clip) = (fit.place(), fit.clip(scale));
            for side in [clip.origin.x, clip.origin.y, clip.right(), clip.bottom()] {
                assert!((side * scale - (side * scale).round()).abs() < 1e-9, "{side} at {scale}");
            }
            for (inner, outer) in [
                (place.origin.x, clip.origin.x),
                (place.origin.y, clip.origin.y),
                (clip.right(), place.right()),
                (clip.bottom(), place.bottom()),
            ] {
                assert!((-1e-6..1.0 / scale).contains(&(inner - outer)), "{place:?} {clip:?}");
            }
        }
        let none = FieldFit::inside(Size::default(), Size::default());
        assert_eq!(none.clip(0.0), none.place());
    }

    #[test]
    fn cells_are_whole_device_pixels_and_the_corner_is_on_one() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let fit = FieldFit::whole_cells(28, 20, Size::new(931.0, 607.0), scale);
            let place = fit.place();
            for pixels in [fit.unit(), place.origin.x, place.origin.y].map(|at| at * scale) {
                assert!((pixels - pixels.round()).abs() < 1e-9, "{pixels} at {scale}");
            }
            assert!(place.size.width <= 931.0 && place.size.height <= 607.0);
        }
        let exact = FieldFit::whole_cells(20, 14, Size::new(480.0, 336.0), 1.25);
        assert_eq!(exact.place(), rect(0.0, 0.0, 480.0, 336.0));
    }

    #[test]
    fn a_cell_is_never_less_than_a_device_pixel() {
        let fit = FieldFit::whole_cells(40, 28, Size::new(20.0, 14.0), 2.0);
        assert_eq!(fit.unit(), 0.5);
        let fit = FieldFit::whole_cells(40, 28, Size::new(10.0, 10.0), 1.0);
        assert_eq!(fit.place(), rect(-15.0, -9.0, 40.0, 28.0));
    }

    #[test]
    fn the_left_and_top_edges_are_on_the_field_and_the_others_are_not() {
        let fit = FieldFit::inside(Size::new(10.0, 10.0), Size::new(100.0, 300.0));
        assert!(fit.holds(Point::new(0.0, 100.0)));
        assert!(fit.holds(Point::new(99.9, 199.9)));
        assert!(!fit.holds(Point::new(100.0, 150.0)));
        assert!(!fit.holds(Point::new(50.0, 200.0)));
        assert!(!fit.holds(Point::new(50.0, 99.9)));
    }

    #[test]
    fn the_painters_transform_takes_the_field_where_to_view_does() {
        let fit = FieldFit::inside(Size::new(20.0, 14.0), Size::new(640.0, 480.0));
        for point in [Point::new(0.0, 0.0), Point::new(3.5, 7.0), Point::new(20.0, 14.0)] {
            assert!(near(fit.transform().apply(point), fit.to_view(point)));
        }
    }

    #[test]
    fn an_empty_or_endless_size_gives_a_finite_fit_of_nothing() {
        let some = Size::new(10.0, 10.0);
        let none = [
            Size::new(0.0, 10.0),
            Size::new(10.0, -1.0),
            Size::new(f64::INFINITY, 10.0),
            Size::new(10.0, f64::NAN),
        ];
        let mut fits: Vec<FieldFit> = Vec::new();
        for size in none {
            fits.extend([FieldFit::inside(size, some), FieldFit::inside(some, size)]);
            fits.push(FieldFit::whole_cells(10, 10, size, 1.0));
        }
        fits.push(FieldFit::whole_cells(0, 10, some, 1.0));
        fits.push(FieldFit::whole_cells(10, 10, some, 0.0));
        fits.push(FieldFit::whole_cells(10, 10, some, f64::INFINITY));
        fits.push(FieldFit::inside(Size::new(1e-300, 1e-300), Size::new(1e300, 1e300)));
        for fit in fits {
            assert_eq!(fit.unit(), 0.0);
            assert_eq!(fit.place(), Rect::default());
            assert_eq!(fit.to_field(Point::new(5.0, 5.0)), Point::default());
            assert_eq!(fit.to_view(Point::new(5.0, 5.0)), Point::default());
            assert!(!fit.holds(Point::default()));
        }
    }

    #[test]
    fn points_of_any_fit_go_there_and_back() {
        let mut random = Random::from_seed(11);
        let mut side = |most: u32| f64::from(random.below(most) + 1) / 4.0;
        for _ in 0..1000 {
            let view = Size::new(side(8000), side(8000));
            let fits = [
                FieldFit::inside(Size::new(side(4000), side(4000)), view),
                FieldFit::whole_cells(side(400) as u32 + 1, side(400) as u32 + 1, view, side(12)),
            ];
            let point = Point::new(side(8000), side(8000));
            for fit in fits {
                assert!(near(fit.to_view(fit.to_field(point)), point), "{fit:?} {point:?}");
                let (on, place) = (fit.to_field(point), fit.place());
                if fit.holds(point) {
                    let back = fit.to_view(on);
                    assert!(back.x >= place.origin.x - 1e-6 && back.y >= place.origin.y - 1e-6);
                    assert!(back.x < place.origin.x + place.size.width + 1e-6);
                    assert!(back.y < place.origin.y + place.size.height + 1e-6);
                }
            }
        }
    }
}
