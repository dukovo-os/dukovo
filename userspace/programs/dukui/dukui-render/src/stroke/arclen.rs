// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-FileCopyrightText: 2018 the Kurbo Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Arc length of segments, and the parameter at an arc length, on `libm`.

use kurbo::{
    CubicBez, Line, ParamCurve, ParamCurveArclen, PathSeg, QuadBez, Vec2,
    common::{
        GAUSS_LEGENDRE_COEFFS_8, GAUSS_LEGENDRE_COEFFS_8_HALF, GAUSS_LEGENDRE_COEFFS_16_HALF,
        GAUSS_LEGENDRE_COEFFS_24_HALF,
    },
};

use super::solve::solve_itp;

/// The length of `seg`, to within `accuracy`.
pub(super) fn arclen(seg: &PathSeg, accuracy: f64) -> f64 {
    match seg {
        PathSeg::Line(line) => line.arclen(accuracy),
        PathSeg::Quad(quad) => quad_arclen(quad),
        PathSeg::Cubic(cubic) => cubic_arclen_rec(cubic, accuracy, 0),
    }
}

/// The parameter at which `seg` has the length `arclen` from its start.
///
/// The root is found with the ITP method, as robust as bisection but
/// typically faster. The method measures increasingly smaller pieces of the
/// curve, which is faster than measuring from the start each time.
pub(super) fn inv_arclen(seg: &PathSeg, arclen: f64, accuracy: f64) -> f64 {
    if let PathSeg::Line(Line { p0, p1 }) = seg {
        return arclen / (*p1 - *p0).hypot();
    }
    if arclen <= 0.0 {
        return 0.0;
    }
    let total_arclen = self::arclen(seg, accuracy);
    if arclen >= total_arclen {
        return 1.0;
    }
    let mut t_last = 0.0;
    let mut arclen_last = 0.0;
    let epsilon = accuracy / total_arclen;
    let n = 1.0 - libm::log2(epsilon).ceil().min(0.0);
    let inner_accuracy = accuracy / n;
    let f = |t: f64| {
        let (range, dir) = if t > t_last { (t_last..t, 1.0) } else { (t..t_last, -1.0) };
        let arc = self::arclen(&seg.subsegment(range), inner_accuracy);
        arclen_last += arc * dir;
        t_last = t;
        arclen_last - arclen
    };
    solve_itp(f, 0.0, 1.0, epsilon, 1, 0.2, -arclen, total_arclen - arclen)
}

/// Arclength of a quadratic Bézier segment.
///
/// This computation is based on an analytical formula. Since that formula suffers
/// from numerical instability when the curve is very close to a straight line, the
/// formula is replaced by Legendre-Gauss quadrature for that case.
///
/// Accuracy should be better than 1e-13 over the entire range.
///
/// Adapted from <http://www.malczak.linuxpl.com/blog/quadratic-bezier-curve-length/>
/// with permission.
fn quad_arclen(q: &QuadBez) -> f64 {
    let d2 = q.p0.to_vec2() - 2.0 * q.p1.to_vec2() + q.p2.to_vec2();
    let a = d2.hypot2();
    let d1 = q.p1 - q.p0;
    let c = d1.hypot2();
    if a < 5e-4 * c {
        // This case happens for nearly straight Béziers.
        //
        // Calculate arclength using Legendre-Gauss quadrature using formula from Behdad
        // in https://github.com/Pomax/BezierInfo-2/issues/77
        let v0 = (-0.492943519233745 * q.p0.to_vec2()
            + 0.430331482911935 * q.p1.to_vec2()
            + 0.0626120363218102 * q.p2.to_vec2())
        .hypot();
        let v1 = ((q.p2 - q.p0) * 0.4444444444444444).hypot();
        let v2 = (-0.0626120363218102 * q.p0.to_vec2() - 0.430331482911935 * q.p1.to_vec2()
            + 0.492943519233745 * q.p2.to_vec2())
        .hypot();
        return v0 + v1 + v2;
    }
    let b = 2.0 * d2.dot(d1);

    let sabc = (a + b + c).sqrt();
    let a2 = libm::pow(a, -0.5);
    let a32 = libm::pow(a2, 3.0);
    let c2 = 2.0 * c.sqrt();
    let ba_c2 = b * a2 + c2;

    let v0 = 0.25 * a2 * a2 * b * (2.0 * sabc - c2) + sabc;
    // The constant is tuned by experiment. The factor of a2 is arbitrary:
    // the test is whether ba_c2 is small, and it must also be
    // scale-invariant. a2 serves, instead of c2 on the right side, because
    // reversing the parametrization leaves it unchanged.
    if ba_c2 * a2 < 1e-13 {
        // This case happens for Béziers with a sharp kink.
        v0
    } else {
        v0 + 0.25
            * a32
            * (4.0 * c * a - b * b)
            * libm::log(((2.0 * a + b) * a2 + 2.0 * sabc) / ba_c2)
    }
}

fn arclen_quadrature_core(coeffs: &[(f64, f64)], dm: Vec2, dm1: Vec2, dm2: Vec2) -> f64 {
    coeffs
        .iter()
        .map(|&(wi, xi)| {
            let d = dm + dm2 * (xi * xi);
            let dpx = (d + dm1 * xi).hypot();
            let dmx = (d - dm1 * xi).hypot();
            (2.25f64.sqrt() * wi) * (dpx + dmx)
        })
        .sum::<f64>()
}

fn cubic_arclen_rec(c: &CubicBez, accuracy: f64, depth: usize) -> f64 {
    let d03 = c.p3 - c.p0;
    let d01 = c.p1 - c.p0;
    let d12 = c.p2 - c.p1;
    let d23 = c.p3 - c.p2;
    let lp_lc = d01.hypot() + d12.hypot() + d23.hypot() - d03.hypot();
    let dd1 = d12 - d01;
    let dd2 = d23 - d12;
    // It might be faster to do direct multiplies, the data dependencies would be shorter.
    // The following values don't have the factor of 3 for first deriv
    let dm = 0.25 * (d01 + d23) + 0.5 * d12; // first derivative at midpoint
    let dm1 = 0.5 * (dd2 + dd1); // second derivative at midpoint
    let dm2 = 0.25 * (dd2 - dd1); // 0.5 * (third derivative at midpoint)

    let est = GAUSS_LEGENDRE_COEFFS_8
        .iter()
        .map(|&(wi, xi)| {
            wi * {
                let d_norm2 = (dm + dm1 * xi + dm2 * (xi * xi)).hypot2();
                let dd_norm2 = (dm1 + dm2 * (2.0 * xi)).hypot2();
                dd_norm2 / d_norm2
            }
        })
        .sum::<f64>();
    let est_gauss8_error = (libm::pow(est, 3.0) * 2.5e-6).min(3e-2) * lp_lc;
    if est_gauss8_error < accuracy {
        return arclen_quadrature_core(GAUSS_LEGENDRE_COEFFS_8_HALF, dm, dm1, dm2);
    }
    let est_gauss16_error = (libm::pow(est, 6.0) * 1.5e-11).min(9e-3) * lp_lc;
    if est_gauss16_error < accuracy {
        return arclen_quadrature_core(GAUSS_LEGENDRE_COEFFS_16_HALF, dm, dm1, dm2);
    }
    let est_gauss24_error = (libm::pow(est, 9.0) * 3.5e-16).min(3.5e-3) * lp_lc;
    if est_gauss24_error < accuracy || depth >= 20 {
        return arclen_quadrature_core(GAUSS_LEGENDRE_COEFFS_24_HALF, dm, dm1, dm2);
    }
    let (c0, c1) = c.subdivide();
    cubic_arclen_rec(&c0, accuracy * 0.5, depth + 1)
        + cubic_arclen_rec(&c1, accuracy * 0.5, depth + 1)
}
