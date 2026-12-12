// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-FileCopyrightText: 2019 the Kurbo Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cubic Bézier approximation of an elliptic arc, on `libm`.

use core::f64::consts::{FRAC_PI_2, PI};

use kurbo::{Arc, PathEl, Point, Vec2};

use super::signum;

/// Calls `p` with the control points of each cubic that approximates `arc`
/// to within `tolerance`.
pub(super) fn to_cubic_beziers<P>(arc: &Arc, tolerance: f64, mut p: P)
where
    P: FnMut(Point, Point, Point),
{
    let mut path = append_iter(arc, tolerance);
    while let Some(PathEl::CurveTo(p1, p2, p3)) = path.next() {
        p(p1, p2, p3);
    }
}

/// An iterator over the cubics that approximate an arc.
fn append_iter(arc: &Arc, tolerance: f64) -> ArcAppendIter {
    let sign = signum(arc.sweep_angle);
    let scaled_err = arc.radii.x.max(arc.radii.y) / tolerance;
    // Number of subdivisions per ellipse based on error tolerance. It may
    // slightly underestimate the error for quadrants.
    let n_err = libm::pow(1.1163 * scaled_err, 1.0 / 6.0).max(3.999_999);
    let n = (n_err * arc.sweep_angle.abs() * (1.0 / (2.0 * PI))).ceil();
    let angle_step = arc.sweep_angle / n;
    let n = n as usize;
    let arm_len = (4.0 / 3.0) * libm::tan((0.25 * angle_step).abs()) * sign;
    let angle0 = arc.start_angle;
    let p0 = sample_ellipse(arc.radii, arc.x_rotation, angle0);

    ArcAppendIter {
        idx: 0,

        center: arc.center,
        radii: arc.radii,
        x_rotation: arc.x_rotation,
        n,
        arm_len,
        angle_step,

        p0,
        angle0,
    }
}

struct ArcAppendIter {
    idx: usize,

    center: Point,
    radii: Vec2,
    x_rotation: f64,
    n: usize,
    arm_len: f64,
    angle_step: f64,

    p0: Vec2,
    angle0: f64,
}

impl Iterator for ArcAppendIter {
    type Item = PathEl;

    fn next(&mut self) -> Option<Self::Item> {
        if self.idx >= self.n {
            return None;
        }

        let angle1 = self.angle0 + self.angle_step;
        let p0 = self.p0;
        let p1 = p0
            + self.arm_len * sample_ellipse(self.radii, self.x_rotation, self.angle0 + FRAC_PI_2);
        let p3 = sample_ellipse(self.radii, self.x_rotation, angle1);
        let p2 =
            p3 - self.arm_len * sample_ellipse(self.radii, self.x_rotation, angle1 + FRAC_PI_2);

        self.angle0 = angle1;
        self.p0 = p3;
        self.idx += 1;

        Some(PathEl::CurveTo(self.center + p1, self.center + p2, self.center + p3))
    }
}

/// Take the ellipse radii, how the radii are rotated, and the sweep angle, and return a point on
/// the ellipse.
fn sample_ellipse(radii: Vec2, x_rotation: f64, angle: f64) -> Vec2 {
    let (angle_sin, angle_cos) = libm::sincos(angle);
    let u = radii.x * angle_cos;
    let v = radii.y * angle_sin;
    rotate_pt(Vec2::new(u, v), x_rotation)
}

/// Rotate `pt` about the origin by `angle` radians.
fn rotate_pt(pt: Vec2, angle: f64) -> Vec2 {
    let (angle_sin, angle_cos) = libm::sincos(angle);
    Vec2::new(pt.x * angle_cos - pt.y * angle_sin, pt.x * angle_sin + pt.y * angle_cos)
}
