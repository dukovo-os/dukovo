// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Points, sizes, rectangles and paths in logical pixels, the painter's
//! shapes (section 22.1 of the DukUI design), and their snapping to a
//! window's device pixels at its scale (section 35.5).
//!
//! Every shape becomes a path of lines and Bézier curves in this module's
//! own types; `kurbo`, which the renderer paints with, appears only in
//! crate-private conversions. Arcs, circles and rounded corners are cut
//! into cubics here with `libm`, since `kurbo`'s own would call the
//! platform's `sin` and `cos` when an app turns its `std` feature on
//! (section 36.3), and the pixels would then differ by processor.

use core::ops::{Add, AddAssign, Mul, Neg, Sub};

mod arc;
mod shape;
mod snap;
mod transform;

pub use shape::{Circle, Line, Path, RoundedRect, Shape};
pub use transform::Transform;

/// Names a point in logical pixels, from the top left of what it is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// From the left.
    pub x: f64,
    /// From the top.
    pub y: f64,
}

/// Holds a distance in logical pixels: how far, and which way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector {
    /// To the right.
    pub x: f64,
    /// Down.
    pub y: f64,
}

/// Holds a size in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// How wide.
    pub width: f64,
    /// How tall.
    pub height: f64,
}

/// Holds a rectangle in logical pixels, its sides along the axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// The top left corner.
    pub origin: Point,
    /// How wide and how tall.
    pub size: Size,
}

impl Point {
    /// The point `x` from the left and `y` from the top.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl Vector {
    /// The distance `x` to the right and `y` down.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl Size {
    /// A size `width` wide and `height` tall.
    #[must_use]
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

impl Add<Vector> for Point {
    type Output = Point;

    fn add(self, by: Vector) -> Point {
        Point::new(self.x + by.x, self.y + by.y)
    }
}

impl AddAssign<Vector> for Point {
    fn add_assign(&mut self, by: Vector) {
        *self = *self + by;
    }
}

impl Sub<Vector> for Point {
    type Output = Point;

    fn sub(self, by: Vector) -> Point {
        Point::new(self.x - by.x, self.y - by.y)
    }
}

impl Sub for Point {
    type Output = Vector;

    fn sub(self, other: Point) -> Vector {
        Vector::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f64> for Point {
    type Output = Point;

    fn mul(self, factor: f64) -> Point {
        Point::new(self.x * factor, self.y * factor)
    }
}

impl Add for Vector {
    type Output = Vector;

    fn add(self, other: Vector) -> Vector {
        Vector::new(self.x + other.x, self.y + other.y)
    }
}

impl AddAssign for Vector {
    fn add_assign(&mut self, other: Vector) {
        *self = *self + other;
    }
}

impl Sub for Vector {
    type Output = Vector;

    fn sub(self, other: Vector) -> Vector {
        Vector::new(self.x - other.x, self.y - other.y)
    }
}

impl Neg for Vector {
    type Output = Vector;

    fn neg(self) -> Vector {
        Vector::new(-self.x, -self.y)
    }
}

impl Mul<f64> for Vector {
    type Output = Vector;

    fn mul(self, factor: f64) -> Vector {
        Vector::new(self.x * factor, self.y * factor)
    }
}

impl Mul<f64> for Size {
    type Output = Size;

    fn mul(self, factor: f64) -> Size {
        Size::new(self.width * factor, self.height * factor)
    }
}

impl Rect {
    /// The rectangle with its top left corner at `origin`.
    #[must_use]
    pub const fn new(origin: Point, size: Size) -> Self {
        Self { origin, size }
    }

    /// The rectangle with `a` and `b` as opposite corners, in either order.
    #[must_use]
    pub fn from_points(a: Point, b: Point) -> Self {
        let origin = Point::new(a.x.min(b.x), a.y.min(b.y));
        Self::new(origin, Size::new((a.x - b.x).abs(), (a.y - b.y).abs()))
    }

    /// The left edge's distance from the left.
    #[must_use]
    pub const fn left(&self) -> f64 {
        self.origin.x
    }

    /// The top edge's distance from the top.
    #[must_use]
    pub const fn top(&self) -> f64 {
        self.origin.y
    }

    /// The right edge's distance from the left.
    #[must_use]
    pub fn right(&self) -> f64 {
        self.origin.x + self.size.width
    }

    /// The bottom edge's distance from the top.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.origin.y + self.size.height
    }

    /// How wide it is.
    #[must_use]
    pub const fn width(&self) -> f64 {
        self.size.width
    }

    /// How tall it is.
    #[must_use]
    pub const fn height(&self) -> f64 {
        self.size.height
    }

    /// The point halfway between the corners.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.origin.x + self.size.width / 2.0, self.origin.y + self.size.height / 2.0)
    }

    /// Whether `point` is inside. The left and top edges are inside and the
    /// right and bottom edges are not, so rectangles that share an edge
    /// never both contain a point on it.
    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.left()
            && point.x < self.right()
            && point.y >= self.top()
            && point.y < self.bottom()
    }

    /// The part both rectangles cover, or `None` when they share no area
    /// (touching edges share none).
    #[must_use]
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let left = self.left().max(other.left());
        let top = self.top().max(other.top());
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if left < right && top < bottom {
            Some(Rect::from_points(Point::new(left, top), Point::new(right, bottom)))
        } else {
            None
        }
    }

    /// The smallest rectangle that holds both.
    #[must_use]
    pub fn union(&self, other: &Rect) -> Rect {
        let left = self.left().min(other.left());
        let top = self.top().min(other.top());
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Rect::from_points(Point::new(left, top), Point::new(right, bottom))
    }

    /// The rectangle with every side moved `by` toward the center. A side
    /// that would pass the center stops there, so the result is at worst a
    /// line or a point, never inside out.
    #[must_use]
    pub fn inset(&self, by: f64) -> Rect {
        let (x, width) = inset_span(self.origin.x, self.size.width, by);
        let (y, height) = inset_span(self.origin.y, self.size.height, by);
        Rect::new(Point::new(x, y), Size::new(width, height))
    }

    /// The rectangle with every side moved `by` away from the center.
    #[must_use]
    pub fn outset(&self, by: f64) -> Rect {
        self.inset(-by)
    }
}

/// One axis of [`Rect::inset`]: where the span starts and how long it is.
fn inset_span(start: f64, length: f64, by: f64) -> (f64, f64) {
    let shrunk = length - 2.0 * by;
    if shrunk < 0.0 { (start + length / 2.0, 0.0) } else { (start + by, shrunk) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect::new(Point::new(x, y), Size::new(width, height))
    }

    #[test]
    fn a_ball_flies_by_its_speed_and_falls_by_its_weight() {
        let (mut ball, mut speed) = (Point::new(10.0, 20.0), Vector::new(3.0, -4.0));
        for _ in 0..2 {
            speed += Vector::new(0.0, 1.0);
            ball += speed;
        }
        assert_eq!((ball, speed), (Point::new(16.0, 15.0), Vector::new(3.0, -2.0)));
    }

    #[test]
    fn a_rect_from_two_corners_is_the_same_in_either_order() {
        let a = Point::new(10.0, 40.0);
        let b = Point::new(4.0, 7.0);
        assert_eq!(Rect::from_points(a, b), rect(4.0, 7.0, 6.0, 33.0));
        assert_eq!(Rect::from_points(b, a), Rect::from_points(a, b));
    }

    #[test]
    fn a_rect_reads_its_width_and_height_from_its_size() {
        let r = rect(3.0, 4.0, 20.0, 7.5);
        assert_eq!((r.width(), r.height()), (20.0, 7.5));
        assert_eq!((r.right(), r.bottom()), (23.0, 11.5));
    }

    #[test]
    fn a_rect_holds_its_left_and_top_edges_but_not_its_right_and_bottom() {
        let r = rect(0.0, 0.0, 10.0, 10.0);
        assert!(r.contains(Point::new(0.0, 0.0)));
        assert!(r.contains(Point::new(9.5, 9.5)));
        assert!(!r.contains(Point::new(10.0, 5.0)));
        assert!(!r.contains(Point::new(5.0, 10.0)));
        assert!(!r.contains(Point::new(-0.1, 5.0)));
    }

    #[test]
    fn rects_that_only_touch_have_no_intersection() {
        let left = rect(0.0, 0.0, 10.0, 10.0);
        let right = rect(10.0, 0.0, 10.0, 10.0);
        assert_eq!(left.intersect(&right), None);
        assert_eq!(left.intersect(&rect(5.0, 5.0, 10.0, 10.0)), Some(rect(5.0, 5.0, 5.0, 5.0)));
    }

    #[test]
    fn the_union_of_two_rects_holds_both() {
        let u = rect(0.0, 0.0, 2.0, 2.0).union(&rect(5.0, 1.0, 1.0, 9.0));
        assert_eq!(u, rect(0.0, 0.0, 6.0, 10.0));
        assert_eq!(u.center(), Point::new(3.0, 5.0));
    }

    #[test]
    fn insetting_past_the_center_leaves_a_point_at_the_center() {
        let r = rect(0.0, 0.0, 10.0, 4.0);
        assert_eq!(r.inset(1.0), rect(1.0, 1.0, 8.0, 2.0));
        assert_eq!(r.inset(3.0), rect(3.0, 2.0, 4.0, 0.0));
        assert_eq!(r.outset(1.0), rect(-1.0, -1.0, 12.0, 6.0));
    }

    #[test]
    fn points_and_vectors_add_and_subtract_as_they_should() {
        let p = Point::new(1.0, 2.0) + Vector::new(3.0, 4.0);
        assert_eq!(p, Point::new(4.0, 6.0));
        assert_eq!(p - Point::new(1.0, 2.0), Vector::new(3.0, 4.0));
        assert_eq!(p - Vector::new(3.0, 4.0), Point::new(1.0, 2.0));
        assert_eq!(-Vector::new(1.0, -2.0) * 2.0, Vector::new(-2.0, 4.0));
        assert_eq!(Size::new(2.0, 3.0) * 2.0, Size::new(4.0, 6.0));
        assert_eq!(Point::new(2.0, 3.0) * 0.5, Point::new(1.0, 1.5));
    }
}
