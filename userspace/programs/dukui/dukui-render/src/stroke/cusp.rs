// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-FileCopyrightText: 2018 the Kurbo Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cusp detection for cubics, on `libm`.

use kurbo::{CubicBez, Nearest, ParamCurve, ParamCurveDeriv, Point, QuadBez};

use super::solve::solve_cubic;

/// Classification result for cusp detection.
#[derive(Debug)]
enum CuspType {
    /// The cusp is a loop.
    Loop,
    /// The cusp has two closely spaced inflection points.
    DoubleInflection,
}

/// Preprocess a cubic Bézier to ease numerical robustness.
///
/// If the cubic Bézier segment has zero or near-zero derivatives as an interior
/// cusp, perturb the control points to make curvature finite, avoiding
/// numerical robustness problems in offset and stroke.
pub(super) fn regularize_cusp(cubic: &CubicBez, dimension: f64) -> CubicBez {
    let mut c = *cubic;
    // First step: if control point is too near the endpoint, nudge it away
    // along the tangent.
    if let Some(cusp_type) = detect_cusp(cubic, dimension) {
        let d01 = c.p1 - c.p0;
        let d01h = d01.hypot();
        let d23 = c.p3 - c.p2;
        let d23h = d23.hypot();
        match cusp_type {
            CuspType::Loop => {
                c.p1 += (dimension / d01h) * d01;
                c.p2 -= (dimension / d23h) * d23;
            }
            CuspType::DoubleInflection => {
                // Avoid making control distance smaller than dimension
                if d01h > 2.0 * dimension {
                    c.p1 -= (dimension / d01h) * d01;
                }
                if d23h > 2.0 * dimension {
                    c.p2 += (dimension / d23h) * d23;
                }
            }
        }
    }
    c
}

/// Detect whether there is a cusp.
///
/// Return a cusp classification if there is a cusp with curvature greater than
/// the reciprocal of the given dimension.
fn detect_cusp(cubic: &CubicBez, dimension: f64) -> Option<CuspType> {
    let d01 = cubic.p1 - cubic.p0;
    let d02 = cubic.p2 - cubic.p0;
    let d03 = cubic.p3 - cubic.p0;
    let d12 = cubic.p2 - cubic.p1;
    let d23 = cubic.p3 - cubic.p2;
    let det_012 = d01.cross(d02);
    let det_123 = d12.cross(d23);
    let det_013 = d01.cross(d03);
    let det_023 = d02.cross(d03);
    if det_012 * det_123 > 0.0 && det_012 * det_013 < 0.0 && det_012 * det_023 < 0.0 {
        let q = cubic.deriv();
        let nearest = quad_nearest(&q, Point::ORIGIN);
        // detect whether curvature at minimum derivative exceeds 1/dimension,
        // without division.
        let d = q.eval(nearest.t);
        let d2 = q.deriv().eval(nearest.t);
        let cross = d.to_vec2().cross(d2.to_vec2());
        if libm::pow(nearest.distance_sq, 3.0) <= libm::pow(cross * dimension, 2.0) {
            let a = 3. * det_012 + det_023 - 2. * det_013;
            let b = -3. * det_012 + det_013;
            let c = det_012;
            let d = b * b - 4. * a * c;
            if d > 0.0 {
                return Some(CuspType::DoubleInflection);
            } else {
                return Some(CuspType::Loop);
            }
        }
    }
    None
}

/// Finds the point of `quad` nearest to `p`, from the roots of a cubic.
fn quad_nearest(quad: &QuadBez, p: Point) -> Nearest {
    fn eval_t(p: Point, t_best: &mut f64, r_best: &mut Option<f64>, t: f64, p0: Point) {
        let r = (p0 - p).hypot2();
        if r_best.is_none_or(|r_best| r < r_best) {
            *r_best = Some(r);
            *t_best = t;
        }
    }
    fn try_t(q: &QuadBez, p: Point, t_best: &mut f64, r_best: &mut Option<f64>, t: f64) -> bool {
        if !(0.0..=1.0).contains(&t) {
            return true;
        }
        eval_t(p, t_best, r_best, t, q.eval(t));
        false
    }
    let d0 = quad.p1 - quad.p0;
    let d1 = quad.p0.to_vec2() + quad.p2.to_vec2() - 2.0 * quad.p1.to_vec2();
    let d = quad.p0 - p;
    let c0 = d.dot(d0);
    let c1 = 2.0 * d0.hypot2() + d.dot(d1);
    let c2 = 3.0 * d1.dot(d0);
    let c3 = d1.hypot2();
    let roots = solve_cubic(c0, c1, c2, c3);
    let mut r_best = None;
    let mut t_best = 0.0;
    let mut need_ends = false;
    if roots.is_empty() {
        need_ends = true;
    }
    for &t in &roots {
        need_ends |= try_t(quad, p, &mut t_best, &mut r_best, t);
    }
    if need_ends {
        eval_t(p, &mut t_best, &mut r_best, 0.0, quad.p0);
        eval_t(p, &mut t_best, &mut r_best, 1.0, quad.p2);
    }

    Nearest { t: t_best, distance_sq: r_best.unwrap() }
}
