// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Elliptical arcs as cubic Béziers, computed with `libm`.
//!
//! An arc is cut into pieces of at most [`MAX_PIECE`], each drawn as one
//! cubic whose handles are 4/3·tan(θ/4) long, so a circle's points stay
//! within 4e-7 times its radius of the circle (a quarter cut in one piece
//! strays 2.7e-4 times it).

use super::Point;
use super::shape::PathElement;
use core::f64::consts::{FRAC_PI_6, PI};

/// The widest angle one cubic spans.
const MAX_PIECE: f64 = FRAC_PI_6;

/// An ellipse's size and turn, and where on it an arc starts and how far it goes.
pub(super) struct ArcOnEllipse {
    pub center: Point,
    pub radius_x: f64,
    pub radius_y: f64,
    /// The turn of the ellipse's x axis, in radians.
    pub rotation: f64,
    /// The angle of the arc's start on the ellipse before its turn, in radians.
    pub start: f64,
    /// How far the arc goes, in radians; positive turns from +x toward +y.
    pub sweep: f64,
}

impl ArcOnEllipse {
    /// Appends the arc's cubics; the path is already at the arc's start.
    pub(super) fn push_cubics(&self, out: &mut Vec<PathElement>) {
        let pieces = libm::ceil(libm::fabs(self.sweep) / MAX_PIECE - 1e-9).max(1.0);
        let step = self.sweep / pieces;
        let handle = 4.0 / 3.0 * libm::tan(step / 4.0);
        let mut from = self.start;
        // `pieces` is a small whole number, so the count is exact.
        for _ in 0..(pieces as u32) {
            let to = from + step;
            let (sin_from, cos_from) = (libm::sin(from), libm::cos(from));
            let (sin_to, cos_to) = (libm::sin(to), libm::cos(to));
            out.push(PathElement::Cubic(
                self.point(cos_from - handle * sin_from, sin_from + handle * cos_from),
                self.point(cos_to + handle * sin_to, sin_to - handle * cos_to),
                self.point(cos_to, sin_to),
            ));
            from = to;
        }
    }

    /// The point of the unit circle's `(u, v)` after the ellipse's size, turn and place.
    fn point(&self, u: f64, v: f64) -> Point {
        let (sin_turn, cos_turn) = (libm::sin(self.rotation), libm::cos(self.rotation));
        let (x, y) = (self.radius_x * u, self.radius_y * v);
        Point::new(
            self.center.x + cos_turn * x - sin_turn * y,
            self.center.y + sin_turn * x + cos_turn * y,
        )
    }
}

/// SVG's elliptical arc from `from` to `to` (SVG 1.1, F.6.5), as the
/// cubics that follow `from`, the last ending exactly at `to`.
///
/// `rotation` is the ellipse's turn in radians. Radii too small to reach
/// `to` are scaled up until they do, and a zero radius is a straight line.
pub(super) fn svg_arc(
    from: Point,
    radii: (f64, f64),
    rotation: f64,
    large_arc: bool,
    sweep_positive: bool,
    to: Point,
) -> Vec<PathElement> {
    let (mut radius_x, mut radius_y) = (libm::fabs(radii.0), libm::fabs(radii.1));
    if from == to {
        return Vec::new();
    }
    if radius_x == 0.0 || radius_y == 0.0 {
        return vec![PathElement::Line(to)];
    }
    let (sin_turn, cos_turn) = (libm::sin(rotation), libm::cos(rotation));
    let (half_x, half_y) = ((from.x - to.x) / 2.0, (from.y - to.y) / 2.0);
    let x1 = cos_turn * half_x + sin_turn * half_y;
    let y1 = cos_turn * half_y - sin_turn * half_x;

    let too_small = x1 * x1 / (radius_x * radius_x) + y1 * y1 / (radius_y * radius_y);
    if too_small > 1.0 {
        let grow = too_small.sqrt();
        radius_x *= grow;
        radius_y *= grow;
    }
    let (rx2, ry2) = (radius_x * radius_x, radius_y * radius_y);
    let reach = (rx2 * ry2 - rx2 * y1 * y1 - ry2 * x1 * x1) / (rx2 * y1 * y1 + ry2 * x1 * x1);
    let side = if large_arc == sweep_positive { -1.0 } else { 1.0 };
    let scale = side * reach.max(0.0).sqrt();
    let center_x1 = scale * radius_x * y1 / radius_y;
    let center_y1 = -scale * radius_y * x1 / radius_x;
    let center = Point::new(
        cos_turn * center_x1 - sin_turn * center_y1 + (from.x + to.x) / 2.0,
        sin_turn * center_x1 + cos_turn * center_y1 + (from.y + to.y) / 2.0,
    );

    let start = libm::atan2((y1 - center_y1) / radius_y, (x1 - center_x1) / radius_x);
    let end = libm::atan2((-y1 - center_y1) / radius_y, (-x1 - center_x1) / radius_x);
    let mut sweep = end - start;
    if sweep_positive && sweep < 0.0 {
        sweep += 2.0 * PI;
    } else if !sweep_positive && sweep > 0.0 {
        sweep -= 2.0 * PI;
    }

    let mut cubics = Vec::new();
    ArcOnEllipse { center, radius_x, radius_y, rotation, start, sweep }.push_cubics(&mut cubics);
    // Rounding leaves the last point a hair off; the path must end where it was told.
    if let Some(PathElement::Cubic(_, _, end_point)) = cubics.last_mut() {
        *end_point = to;
    }
    cubics
}
