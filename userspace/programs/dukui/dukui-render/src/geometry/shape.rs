// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The painter's shapes (section 22.1 of the DukUI design): what `fill`,
//! `stroke` and `clip` take, each as the path it outlines.

use super::arc::{ArcOnEllipse, svg_arc};
use super::{Point, Rect, Vector};
use crate::stroke::{Join, StrokeStyle};
use core::f64::consts::{FRAC_PI_2, SQRT_2};
use std::sync::LazyLock;

/// One step of a path, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PathElement {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

/// How exactly the nearest place on a curve is found, in logical pixels.
const NEAREST: f64 = 0.01;

mod sealed {
    /// Keeps the shapes to this module's, so the trait can grow without breaking an app.
    pub trait Sealed {}
}

/// Marks what the painter can fill, stroke or clip to: a [`Rect`], a [`RoundedRect`], a [`Circle`],
/// a [`Line`] or a [`Path`].
pub trait Shape: sealed::Sealed {
    /// The shape's outline as a path.
    fn to_path(&self) -> Path;

    /// Whether `point` is in what a fill of the shape covers. An open
    /// subpath counts as closed by a straight line, as `fill` closes it.
    fn contains(&self, point: Point) -> bool {
        use kurbo::Shape as _;
        let mut closed = kurbo::BezPath::new();
        for step in self.to_path().to_kurbo() {
            if matches!(step, kurbo::PathEl::MoveTo(_)) && !closed.elements().is_empty() {
                closed.close_path();
            }
            closed.push(step);
        }
        if !closed.elements().is_empty() {
            closed.close_path();
        }
        closed.contains(kurbo::Point::new(point.x, point.y))
    }

    /// Whether the shape's outline passes within `reach` of `point`, which
    /// is how a press finds a line: half its width, and as much more as a
    /// hand needs.
    fn is_near(&self, point: Point, reach: f64) -> bool {
        use kurbo::ParamCurveNearest as _;
        let point = kurbo::Point::new(point.x, point.y);
        let near = |part: kurbo::PathSeg| part.nearest(point, NEAREST).distance_sq;
        self.to_path().to_kurbo().segments().any(|part| near(part) <= reach * reach)
    }

    /// What a stroke of `style` along the outline fills, by the even-odd
    /// rule, where the shape knows it from its own measures: the band
    /// between two shapes of its kind, half the stroke's width outside it
    /// and inside it. Any other stroke is expanded from the path.
    #[doc(hidden)]
    fn band(&self, _style: &StrokeStyle) -> Option<Path> {
        None
    }
}

/// The quarters of a unit circle about the origin, clockwise from its top,
/// each as the handles and ends of the cubics of an [`ArcOnEllipse`].
static QUARTERS: LazyLock<[Vec<PathElement>; 4]> = LazyLock::new(|| {
    [-FRAC_PI_2, 0.0, FRAC_PI_2, 2.0 * FRAC_PI_2].map(|start| {
        let mut cubics = Vec::new();
        ArcOnEllipse {
            center: Point::default(),
            radius_x: 1.0,
            radius_y: 1.0,
            rotation: 0.0,
            start,
            sweep: FRAC_PI_2,
        }
        .push_cubics(&mut cubics);
        cubics
    })
});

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

    /// Appends quarter `quarter` of the circle of `radius` about `center`,
    /// clockwise from its top; the path is already where it starts.
    fn quarter(&mut self, quarter: usize, center: Point, radius: f64) {
        let on = |p: Point| Point::new(center.x + radius * p.x, center.y + radius * p.y);
        self.elements.extend(QUARTERS[quarter].iter().map(|element| match *element {
            PathElement::Cubic(c1, c2, to) => PathElement::Cubic(on(c1), on(c2), on(to)),
            other => other,
        }));
    }

    /// The path and then `inner`'s, if there is one.
    fn around(mut self, inner: Option<Path>) -> Path {
        self.elements.extend(inner.into_iter().flat_map(|inner| inner.elements));
        self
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

    fn band(&self, style: &StrokeStyle) -> Option<Path> {
        RoundedRect::new(*self, 0.0).band(style)
    }
}

impl Shape for Circle {
    fn to_path(&self) -> Path {
        let mut path = Path::new();
        path.move_to(Point::new(self.center.x + self.radius, self.center.y));
        for quarter in [1, 2, 3, 0] {
            path.quarter(quarter, self.center, self.radius);
        }
        path.close();
        path
    }

    fn band(&self, style: &StrokeStyle) -> Option<Path> {
        let half = style.solid()? / 2.0;
        let of = |radius: f64| Circle::new(self.center, radius).to_path();
        (self.radius > 0.0).then(|| {
            let inside = self.radius - half;
            of(self.radius + half).around((inside > 0.0).then(|| of(inside)))
        })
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
            (Point::new(right - r, top), Point::new(right - r, top + r)),
            (Point::new(right, bottom - r), Point::new(right - r, bottom - r)),
            (Point::new(left + r, bottom), Point::new(left + r, bottom - r)),
            (Point::new(left, top + r), Point::new(left + r, top + r)),
        ];
        for (quarter, (side_end, corner_center)) in sides.into_iter().enumerate() {
            path.line_to(side_end);
            path.quarter(quarter, corner_center, r);
        }
        path.close();
        path
    }

    fn band(&self, style: &StrokeStyle) -> Option<Path> {
        let half = style.solid()? / 2.0;
        // A side of no length turns back at its ends, where no join reaches.
        if !(self.rect.size.width > 0.0 && self.rect.size.height > 0.0) {
            return None;
        }
        let of = |rect: Rect, radius: f64| {
            if radius > 0.0 { RoundedRect::new(rect, radius).to_path() } else { rect.to_path() }
        };
        // Corners that are square are joined as the style has it.
        let outside = match style.joined() {
            _ if self.radius > 0.0 => self.radius + half,
            (Join::Round, _) => half,
            (Join::Miter, limit) if limit >= SQRT_2 => 0.0,
            (Join::Miter | Join::Bevel, _) => return None,
        };
        let inner = self.rect.inset(half);
        let hollow = inner.size.width > 0.0 && inner.size.height > 0.0;
        let inside = hollow.then(|| of(inner, self.radius - half));
        Some(of(self.rect.outset(half), outside).around(inside))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;
    use core::f64::consts::PI;

    #[test]
    fn a_press_finds_what_a_fill_covers_and_a_line_from_beside_it() {
        let disk = Circle::new(Point::new(20.0, 20.0), 10.0);
        assert!(Shape::contains(&disk, Point::new(26.0, 26.0)));
        assert!(!Shape::contains(&disk, Point::new(28.0, 28.0)), "in its box, outside of it");
        let mut mark = Path::new();
        mark.move_to(Point::new(0.0, 0.0));
        mark.quad_to(Point::new(50.0, 0.0), Point::new(50.0, 50.0));
        // The curve passes at (37.5, 12.5), its handle does not count.
        assert!(mark.is_near(Point::new(39.0, 11.0), 3.0));
        assert!(!mark.is_near(Point::new(50.0, 0.0), 12.0));
        assert!(!mark.is_near(Point::new(-4.0, 0.0), 3.0), "past its end");
        assert!(mark.contains(Point::new(30.0, 20.0)), "closed by a straight line");
        assert!(!Path::new().is_near(Point::default(), 1000.0));
    }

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
    fn a_band_is_what_the_stroker_fills() {
        let rect = Rect::new(Point::new(3.0, 5.0), Size::new(40.0, 22.0));
        let round = StrokeStyle::new(2.0);
        let miter = StrokeStyle::new(3.0).join(Join::Miter);
        let shapes: [(&str, Box<dyn Shape>, &StrokeStyle); 7] = [
            ("rounded", Box::new(RoundedRect::new(rect, 6.0)), &round),
            ("a radius under half the width", Box::new(RoundedRect::new(rect, 0.4)), &round),
            ("a pill", Box::new(RoundedRect::new(rect, 11.0)), &miter),
            ("square, round joins", Box::new(rect), &round),
            ("square, miters", Box::new(rect), &miter),
            ("a circle", Box::new(Circle::new(Point::new(20.0, 16.0), 9.0)), &round),
            ("a small circle", Box::new(Circle::new(Point::new(20.0, 16.0), 1.2)), &round),
        ];
        for (name, shape, style) in shapes {
            let band = shape.band(style).expect(name).to_kurbo();
            let stroked = crate::stroke::stroke(&shape.to_path().to_kurbo(), style, 1e-4);
            let mut held = 0;
            for down in 0..320 {
                for across in 0..460 {
                    let at = kurbo::Point::new(
                        f64::from(across) / 10.0 + 0.013,
                        f64::from(down) / 10.0 + 0.017,
                    );
                    let inside = kurbo::Shape::winding(&band, at) % 2 != 0;
                    let wanted = kurbo::Shape::winding(&stroked, at) != 0;
                    if inside != wanted {
                        // Only where an edge of the two passes.
                        let near = [(0.01, 0.0), (-0.01, 0.0), (0.0, 0.01), (0.0, -0.01)];
                        let edge = near
                            .iter()
                            .any(|&by| (kurbo::Shape::winding(&stroked, at + by) != 0) != wanted);
                        assert!(edge, "{name} at {at:?}");
                    }
                    held += i32::from(inside);
                }
            }
            assert!(held > 0, "{name}");
        }
    }

    #[test]
    fn a_stroke_that_is_no_band_is_left_to_the_stroker() {
        let rect = Rect::new(Point::new(3.0, 5.0), Size::new(40.0, 22.0));
        let line = StrokeStyle::new(1.0);
        let level = Rect::new(Point::new(3.0, 5.0), Size::new(40.0, 0.0));
        assert!(level.band(&line.clone().join(Join::Miter)).is_none());
        assert!(rect.band(&line.clone().dashes(&[2.0, 1.0])).is_none());
        assert!(rect.band(&line.clone().join(Join::Bevel)).is_none());
        assert!(rect.band(&line.clone().join(Join::Miter).miter_limit(1.0)).is_none());
        assert!(Circle::new(Point::default(), 0.0).band(&line).is_none());
        assert!(rect.to_path().band(&line).is_none());
        // One wider than the shape has no hole.
        let dot = Circle::new(Point::default(), 0.7).band(&StrokeStyle::new(2.0)).unwrap();
        assert_eq!(kurbo::Shape::winding(&dot.to_kurbo(), kurbo::Point::new(0.1, 0.3)), 1);
        let wide = rect.band(&StrokeStyle::new(30.0)).unwrap();
        let moves = wide.elements.iter().filter(|step| matches!(step, PathElement::Move(_)));
        assert_eq!(moves.count(), 1);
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
