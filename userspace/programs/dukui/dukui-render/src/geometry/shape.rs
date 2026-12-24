// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The painter's shapes (section 22.1 of the DukUI design): what `fill`,
//! `stroke` and `clip` take, each as the path it outlines.

use super::arc::{ArcOnEllipse, svg_arc};
use super::{Point, Rect, Vector};
use core::f64::consts::FRAC_PI_2;

/// One step of a path, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PathElement {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

mod sealed {
    /// Keeps the shapes to this module's, so the trait can grow without breaking an app.
    pub trait Sealed {}
}

/// Marks what the painter can fill, stroke or clip to: a [`Rect`], a [`RoundedRect`], a [`Circle`],
/// a [`Line`] or a [`Path`].
pub trait Shape: sealed::Sealed {
    /// The shape's outline as a path.
    fn to_path(&self) -> Path;
}

/// Describes a rectangle with rounded corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedRect {
    rect: Rect,
    radius: f64,
}

impl RoundedRect {
    /// `rect` with every corner rounded by `radius`. A radius over half the
    /// shorter side is cut to it, which makes the shorter sides half circles.
    #[must_use]
    pub fn new(rect: Rect, radius: f64) -> Self {
        let most = rect.size.width.min(rect.size.height) / 2.0;
        Self { rect, radius: radius.clamp(0.0, most.max(0.0)) }
    }

    /// The radius of the corners as drawn.
    #[must_use]
    pub const fn radius(&self) -> f64 {
        self.radius
    }
}

/// Describes a circle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    center: Point,
    radius: f64,
}

impl Circle {
    /// The circle around `center` with `radius`.
    #[must_use]
    pub const fn new(center: Point, radius: f64) -> Self {
        Self { center, radius }
    }
}

/// Describes a straight line between two points. It has no inside, so it is stroked, never filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    from: Point,
    to: Point,
}

impl Line {
    /// The line from `from` to `to`.
    #[must_use]
    pub const fn new(from: Point, to: Point) -> Self {
        Self { from, to }
    }
}

/// Holds lines and curves, in subpaths that each start at a `move_to`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    elements: Vec<PathElement>,
}

impl Path {
    /// A path with no steps.
    #[must_use]
    pub const fn new() -> Self {
        Self { elements: Vec::new() }
    }

    /// Starts a subpath at `to`.
    pub fn move_to(&mut self, to: Point) {
        self.elements.push(PathElement::Move(to));
    }

    /// A straight line to `to`.
    pub fn line_to(&mut self, to: Point) {
        self.elements.push(PathElement::Line(to));
    }

    /// A quadratic Bézier to `to`, bent toward `control`.
    pub fn quad_to(&mut self, control: Point, to: Point) {
        self.elements.push(PathElement::Quad(control, to));
    }

    /// A cubic Bézier to `to`, leaving toward `control_1` and arriving from `control_2`.
    pub fn cubic_to(&mut self, control_1: Point, control_2: Point, to: Point) {
        self.elements.push(PathElement::Cubic(control_1, control_2, to));
    }

    /// An elliptical arc to `to`, as SVG's `A` command draws it.
    ///
    /// `radii` are the ellipse's, `rotation` is the turn of its x axis in
    /// radians. Of the four arcs that join the two points, `large_arc`
    /// picks the one over half the ellipse and `clockwise` the one drawn
    /// from +x toward +y (clockwise on screen). Radii too small to reach
    /// `to` grow until they do, and a zero radius is a straight line. With
    /// no current point the path starts at `to`.
    pub fn arc_to(
        &mut self,
        radii: Vector,
        rotation: f64,
        large_arc: bool,
        clockwise: bool,
        to: Point,
    ) {
        let Some(from) = self.current_point() else {
            self.move_to(to);
            return;
        };
        let arc = svg_arc(from, (radii.x, radii.y), rotation, large_arc, clockwise, to);
        self.elements.extend(arc);
    }

    /// Ends the subpath with a line back to its start.
    pub fn close(&mut self) {
        self.elements.push(PathElement::Close);
    }

    /// Where the next step starts from, or `None` before the first `move_to`.
    fn current_point(&self) -> Option<Point> {
        let mut start = None;
        let mut current = None;
        for element in &self.elements {
            match *element {
                PathElement::Move(to) => {
                    start = Some(to);
                    current = Some(to);
                }
                PathElement::Line(to) | PathElement::Quad(_, to) | PathElement::Cubic(_, _, to) => {
                    current = Some(to);
                }
                PathElement::Close => current = start,
            }
        }
        current
    }

    /// The rectangle this path outlines if it is exactly what [`Rect`]'s
    /// outline is: four straight sides along the axes, closed. The painter
    /// draws such a path as a rectangle, which the pipeline fills faster.
    pub(crate) fn as_rect(&self) -> Option<Rect> {
        let [
            PathElement::Move(a),
            PathElement::Line(b),
            PathElement::Line(c),
            PathElement::Line(d),
            PathElement::Close,
        ] = self.elements[..]
        else {
            return None;
        };
        let along_x_first = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
        let along_y_first = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
        (along_x_first || along_y_first).then(|| Rect::from_points(a, c))
    }

    /// The path as the renderer's own, for painting.
    pub(crate) fn to_kurbo(&self) -> kurbo::BezPath {
        let point = |p: Point| kurbo::Point::new(p.x, p.y);
        let mut out = kurbo::BezPath::new();
        for element in &self.elements {
            match *element {
                PathElement::Move(to) => out.move_to(point(to)),
                PathElement::Line(to) => out.line_to(point(to)),
                PathElement::Quad(control, to) => out.quad_to(point(control), point(to)),
                PathElement::Cubic(c1, c2, to) => out.curve_to(point(c1), point(c2), point(to)),
                PathElement::Close => out.close_path(),
            }
        }
        out
    }
}

impl sealed::Sealed for Rect {}
impl sealed::Sealed for RoundedRect {}
impl sealed::Sealed for Circle {}
impl sealed::Sealed for Line {}
impl sealed::Sealed for Path {}

impl Shape for Path {
    fn to_path(&self) -> Path {
        self.clone()
    }
}

impl Shape for Line {
    fn to_path(&self) -> Path {
        let mut path = Path::new();
        path.move_to(self.from);
        path.line_to(self.to);
        path
    }
}

impl Shape for Rect {
    fn to_path(&self) -> Path {
        let mut path = Path::new();
        path.move_to(Point::new(self.left(), self.top()));
        path.line_to(Point::new(self.right(), self.top()));
        path.line_to(Point::new(self.right(), self.bottom()));
        path.line_to(Point::new(self.left(), self.bottom()));
        path.close();
        path
    }
}

impl Shape for Circle {
    fn to_path(&self) -> Path {
        let mut path = Path::new();
        path.move_to(Point::new(self.center.x + self.radius, self.center.y));
        ArcOnEllipse {
            center: self.center,
            radius_x: self.radius,
            radius_y: self.radius,
            rotation: 0.0,
            start: 0.0,
            sweep: 4.0 * FRAC_PI_2,
        }
        .push_cubics(&mut path.elements);
        path.close();
        path
    }
}

impl Shape for RoundedRect {
    fn to_path(&self) -> Path {
        let (left, top) = (self.rect.left(), self.rect.top());
        let (right, bottom) = (self.rect.right(), self.rect.bottom());
        let r = self.radius;
        let mut path = Path::new();
        path.move_to(Point::new(left + r, top));
        // Clockwise from the top edge; each corner is a quarter turn about its own center.
        let sides = [
            (Point::new(right - r, top), Point::new(right - r, top + r), -FRAC_PI_2),
            (Point::new(right, bottom - r), Point::new(right - r, bottom - r), 0.0),
            (Point::new(left + r, bottom), Point::new(left + r, bottom - r), FRAC_PI_2),
            (Point::new(left, top + r), Point::new(left + r, top + r), 2.0 * FRAC_PI_2),
        ];
        for (side_end, corner_center, start) in sides {
            path.line_to(side_end);
            ArcOnEllipse {
                center: corner_center,
                radius_x: r,
                radius_y: r,
                rotation: 0.0,
                start,
                sweep: FRAC_PI_2,
            }
            .push_cubics(&mut path.elements);
        }
        path.close();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;
    use core::f64::consts::PI;

    fn at(cubic: (Point, Point, Point, Point), t: f64) -> Point {
        let (p0, p1, p2, p3) = cubic;
        let u = 1.0 - t;
        let weight = |a: f64, b: f64, c: f64, d: f64| {
            u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
        };
        Point::new(weight(p0.x, p1.x, p2.x, p3.x), weight(p0.y, p1.y, p2.y, p3.y))
    }

    /// The farthest any sampled point of the path's cubics lies from `center`'s `radius`.
    fn worst_miss(path: &Path, center: Point, radius: f64) -> f64 {
        let mut from = Point::default();
        let mut worst = 0.0_f64;
        for element in &path.elements {
            match *element {
                PathElement::Move(to) | PathElement::Line(to) => from = to,
                PathElement::Cubic(c1, c2, to) => {
                    for step in 0..=50 {
                        let p = at((from, c1, c2, to), f64::from(step) / 50.0);
                        let d = p - center;
                        worst = worst.max(libm::fabs(libm::hypot(d.x, d.y) - radius));
                    }
                    from = to;
                }
                PathElement::Quad(..) | PathElement::Close => {}
            }
        }
        worst
    }

    #[test]
    fn a_circle_stays_within_a_millionth_of_its_radius_at_every_angle() {
        for (center, radius) in [
            (Point::new(0.0, 0.0), 1.0),
            (Point::new(40.0, -12.0), 1.5),
            (Point::new(3.0, 3.0), 0.25),
        ] {
            let path = Circle::new(center, radius).to_path();
            assert!(worst_miss(&path, center, radius) < 1e-6, "radius {radius}");
        }
    }

    #[test]
    fn a_circle_closes_where_it_began() {
        let path = Circle::new(Point::new(5.0, 5.0), 2.0).to_path();
        let Some(PathElement::Cubic(_, _, last)) = path.elements.iter().rev().nth(1).copied()
        else {
            panic!("a circle ends in a cubic and a close");
        };
        assert!(libm::fabs(last.x - 7.0) < 1e-12 && libm::fabs(last.y - 5.0) < 1e-12);
    }

    #[test]
    fn an_svg_arc_ends_exactly_at_its_end_point_and_keeps_to_its_circle() {
        let mut path = Path::new();
        let start = Point::new(10.0, 0.0);
        let end = Point::new(0.0, 10.0);
        path.move_to(start);
        path.arc_to(Vector::new(10.0, 10.0), 0.0, false, true, end);
        assert_eq!(path.current_point(), Some(end));
        assert!(worst_miss(&path, Point::new(0.0, 0.0), 10.0) < 1e-5);
    }

    #[test]
    fn the_large_arc_goes_the_long_way_round() {
        let mut path = Path::new();
        path.move_to(Point::new(10.0, 0.0));
        path.arc_to(Vector::new(10.0, 10.0), 0.0, true, true, Point::new(0.0, 10.0));
        // Three quarters of a circle about (10, 10), 30 degrees a piece.
        assert_eq!(path.elements.len(), 1 + 9);
        assert!(worst_miss(&path, Point::new(10.0, 10.0), 10.0) < 1e-5);
    }

    #[test]
    fn radii_too_small_to_reach_the_end_grow_to_a_half_circle() {
        let mut path = Path::new();
        path.move_to(Point::new(-10.0, 0.0));
        path.arc_to(Vector::new(1.0, 1.0), 0.0, false, true, Point::new(10.0, 0.0));
        assert!(worst_miss(&path, Point::new(0.0, 0.0), 10.0) < 1e-5);
    }

    #[test]
    fn a_zero_radius_arc_is_a_straight_line() {
        let mut path = Path::new();
        path.move_to(Point::new(0.0, 0.0));
        path.arc_to(Vector::new(0.0, 5.0), 0.0, false, true, Point::new(3.0, 4.0));
        assert_eq!(path.elements[1], PathElement::Line(Point::new(3.0, 4.0)));
    }

    #[test]
    fn an_arc_with_no_current_point_starts_the_path_at_its_end() {
        let mut path = Path::new();
        path.arc_to(Vector::new(5.0, 5.0), 0.0, false, true, Point::new(1.0, 2.0));
        assert_eq!(path.elements, [PathElement::Move(Point::new(1.0, 2.0))]);
    }

    #[test]
    fn a_turned_ellipse_arc_reaches_its_end_point() {
        let mut path = Path::new();
        let end = Point::new(20.0, 5.0);
        path.move_to(Point::new(0.0, 0.0));
        path.arc_to(Vector::new(30.0, 8.0), PI / 6.0, false, false, end);
        assert_eq!(path.current_point(), Some(end));
    }

    #[test]
    fn a_rounded_rect_with_a_radius_over_half_its_side_becomes_a_stadium() {
        let rect = Rect::new(Point::new(0.0, 0.0), Size::new(40.0, 10.0));
        let rounded = RoundedRect::new(rect, 100.0);
        assert_eq!(rounded.radius(), 5.0);
        let path = rounded.to_path();
        // The error of a cubic grows with the radius: a millionth of it, here 5.
        let left_cap = Point::new(5.0, 5.0);
        let right_cap = Point::new(35.0, 5.0);
        let mut from = Point::default();
        for element in &path.elements {
            match *element {
                PathElement::Move(to) | PathElement::Line(to) => from = to,
                PathElement::Cubic(c1, c2, to) => {
                    for step in 0..=20 {
                        let p = at((from, c1, c2, to), f64::from(step) / 20.0);
                        let (a, b) = (p - left_cap, p - right_cap);
                        let miss = libm::fabs(libm::hypot(a.x, a.y) - 5.0)
                            .min(libm::fabs(libm::hypot(b.x, b.y) - 5.0));
                        assert!(miss < 1e-6 * 5.0, "a point strays {miss} from both caps");
                    }
                    from = to;
                }
                PathElement::Quad(..) | PathElement::Close => {}
            }
        }
    }

    #[test]
    fn a_negative_radius_is_a_plain_rect() {
        let rect = Rect::new(Point::new(1.0, 2.0), Size::new(3.0, 4.0));
        assert_eq!(RoundedRect::new(rect, -3.0).radius(), 0.0);
    }

    #[test]
    fn a_path_keeps_its_steps_for_the_renderer() {
        let mut path = Path::new();
        path.move_to(Point::new(0.0, 0.0));
        path.line_to(Point::new(1.0, 0.0));
        path.quad_to(Point::new(2.0, 0.0), Point::new(2.0, 1.0));
        path.cubic_to(Point::new(2.0, 2.0), Point::new(1.0, 2.0), Point::new(0.0, 1.0));
        path.close();
        let kurbo = path.to_kurbo();
        assert_eq!(kurbo.elements().len(), 5);
        assert_eq!(
            Line::new(Point::new(0.0, 0.0), Point::new(1.0, 1.0)).to_path().elements.len(),
            2
        );
        assert_eq!(
            Rect::new(Point::new(0.0, 0.0), Size::new(1.0, 1.0)).to_path().elements.len(),
            5
        );
    }
}
