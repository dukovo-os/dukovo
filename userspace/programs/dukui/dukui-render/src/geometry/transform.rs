// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The affine transform that `transform(transform, f)` applies to what `f` draws.

use super::{Point, Vector};

/// Moves, scales, turns or skews the plane, kept as six numbers.
///
/// A point `(x, y)` goes to `(a·x + c·y + e, b·x + d·y + f)`, the order SVG
/// and `kurbo` use. The default is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    coefficients: [f64; 6],
}

impl Default for Transform {
    fn default() -> Self {
        Self::identity()
    }
}

impl Transform {
    /// The transform that leaves every point where it is.
    #[must_use]
    pub const fn identity() -> Self {
        Self { coefficients: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] }
    }

    /// The transform of six numbers: a point `(x, y)` goes to
    /// `(a·x + c·y + e, b·x + d·y + f)`.
    #[must_use]
    pub const fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Self {
        Self { coefficients: [a, b, c, d, e, f] }
    }

    /// The transform of the renderer's own `affine`.
    pub(crate) const fn new_of(affine: kurbo::Affine) -> Self {
        Self { coefficients: affine.as_coeffs() }
    }

    /// A move by `by`.
    #[must_use]
    pub const fn translate(by: Vector) -> Self {
        Self { coefficients: [1.0, 0.0, 0.0, 1.0, by.x, by.y] }
    }

    /// A scale by `factor` about the origin.
    #[must_use]
    pub const fn scale(factor: f64) -> Self {
        Self { coefficients: [factor, 0.0, 0.0, factor, 0.0, 0.0] }
    }

    /// A turn by `angle` radians about the origin, from +x toward +y (clockwise on screen).
    #[must_use]
    pub fn rotate(angle: f64) -> Self {
        let (sin, cos) = (libm::sin(angle), libm::cos(angle));
        Self { coefficients: [cos, sin, -sin, cos, 0.0, 0.0] }
    }

    /// The transform that does `self` and then `next`.
    #[must_use]
    pub fn then(&self, next: &Transform) -> Transform {
        let [a1, b1, c1, d1, e1, f1] = self.coefficients;
        let [a2, b2, c2, d2, e2, f2] = next.coefficients;
        Transform {
            coefficients: [
                a2 * a1 + c2 * b1,
                b2 * a1 + d2 * b1,
                a2 * c1 + c2 * d1,
                b2 * c1 + d2 * d1,
                a2 * e1 + c2 * f1 + e2,
                b2 * e1 + d2 * f1 + f2,
            ],
        }
    }

    /// Where `point` goes.
    #[must_use]
    pub fn apply(&self, point: Point) -> Point {
        let [a, b, c, d, e, f] = self.coefficients;
        Point::new(a * point.x + c * point.y + e, b * point.x + d * point.y + f)
    }

    /// What `vector` becomes. A distance has no place, so the move in the
    /// transform does not touch it.
    #[must_use]
    pub fn apply_vector(&self, vector: Vector) -> Vector {
        let [a, b, c, d, _, _] = self.coefficients;
        Vector::new(a * vector.x + c * vector.y, b * vector.x + d * vector.y)
    }

    /// The transform that undoes this one, or `None` when it flattens the
    /// plane onto a line (or is not finite) and nothing can undo it.
    #[must_use]
    pub fn inverse(&self) -> Option<Transform> {
        let [a, b, c, d, e, f] = self.coefficients;
        let determinant = a * d - b * c;
        if determinant == 0.0 || !determinant.is_finite() {
            return None;
        }
        Some(Transform {
            coefficients: [
                d / determinant,
                -b / determinant,
                -c / determinant,
                a / determinant,
                (c * f - d * e) / determinant,
                (b * e - a * f) / determinant,
            ],
        })
    }

    /// The same transform as the renderer's affine, built from the six numbers.
    pub(crate) fn to_kurbo(self) -> kurbo::Affine {
        kurbo::Affine::new(self.coefficients)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::FRAC_PI_2;

    fn near(a: Point, b: Point) -> bool {
        libm::fabs(a.x - b.x) < 1e-12 && libm::fabs(a.y - b.y) < 1e-12
    }

    #[test]
    fn the_default_transform_leaves_points_alone() {
        let p = Point::new(3.5, -2.0);
        assert_eq!(Transform::default().apply(p), p);
    }

    #[test]
    fn a_quarter_turn_takes_right_to_down() {
        let turned = Transform::rotate(FRAC_PI_2).apply(Point::new(1.0, 0.0));
        assert!(near(turned, Point::new(0.0, 1.0)));
    }

    #[test]
    fn then_does_the_first_transform_first() {
        let t = Transform::scale(2.0).then(&Transform::translate(Vector::new(10.0, 0.0)));
        assert_eq!(t.apply(Point::new(1.0, 1.0)), Point::new(12.0, 2.0));
    }

    #[test]
    fn the_inverse_of_a_transform_takes_its_points_back() {
        let t = Transform::rotate(0.7)
            .then(&Transform::scale(1.5))
            .then(&Transform::translate(Vector::new(-4.0, 9.0)));
        let back = t.inverse().expect("a turn, a scale and a move can be undone");
        for p in [Point::new(0.0, 0.0), Point::new(12.5, -3.0), Point::new(-100.0, 77.0)] {
            assert!(near(back.apply(t.apply(p)), p));
        }
    }

    #[test]
    fn a_transform_that_flattens_the_plane_has_no_inverse() {
        assert_eq!(Transform::scale(0.0).inverse(), None);
    }

    #[test]
    fn a_distance_ignores_the_move() {
        let t = Transform::translate(Vector::new(5.0, 5.0)).then(&Transform::scale(2.0));
        assert_eq!(t.apply_vector(Vector::new(1.0, 2.0)), Vector::new(2.0, 4.0));
    }

    #[test]
    fn the_renderer_gets_the_same_six_numbers() {
        let t = Transform::rotate(0.3).then(&Transform::translate(Vector::new(1.0, 2.0)));
        let p = Point::new(7.0, -1.0);
        let k = t.to_kurbo() * kurbo::Point::new(p.x, p.y);
        assert!(near(t.apply(p), Point::new(k.x, k.y)));
    }
}
