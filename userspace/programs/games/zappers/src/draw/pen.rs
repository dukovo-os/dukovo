// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every drawing of the game is made with: shapes from their corners,
//! gradients of colors at even distances, light that falls off round a
//! middle, and sprites that are drawn in the field's units.

use dukui::layout::{Circle, Path, Point, Rect, Size, Vector};
use dukui::render::{Cap, Join, Painter, Sprite, StrokeStyle, Transform};
use dukui::style::{Color, Gradient};

/// Numbers from 0 to 1 that follow from a seed, for how something looks.
/// They never touch a game.
pub(super) struct Dice(u32);

impl Dice {
    pub(super) fn new(seed: u32) -> Dice {
        Dice(seed)
    }

    pub(super) fn part(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let mut mixed = (self.0 ^ (self.0 >> 15)).wrapping_mul(1 | self.0);
        mixed ^= mixed.wrapping_add((mixed ^ (mixed >> 7)).wrapping_mul(61 | mixed));
        f64::from(mixed ^ (mixed >> 14)) / 4_294_967_296.0
    }

    /// One number of `count`, from 0.
    pub(super) fn below(&mut self, count: usize) -> usize {
        (self.part() * count as f64) as usize
    }
}

pub(super) fn at(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

/// The shape with these corners.
pub(super) fn corners(places: &[(f64, f64)]) -> Path {
    let mut path = Path::new();
    for (number, &(x, y)) in places.iter().enumerate() {
        if number == 0 { path.move_to(at(x, y)) } else { path.line_to(at(x, y)) }
    }
    path.close();
    path
}

/// The same from the left to the right.
pub(super) fn mirrored(places: &[(f64, f64)]) -> Vec<(f64, f64)> {
    places.iter().map(|&(x, y)| (-x, y)).collect()
}

/// The six corners of a hexagon round `(x, y)`, the first of them `turned`
/// from the right.
pub(super) fn hexagon((x, y): (f64, f64), radius: f64, turned: f64) -> Vec<(f64, f64)> {
    let corner = |number: u32| f64::from(number) * std::f64::consts::TAU / 6.0 + turned;
    (0..6).map(|n| (x + corner(n).cos() * radius, y + corner(n).sin() * radius)).collect()
}

/// An ellipse round `(x, y)`.
pub(super) fn ellipse((x, y): (f64, f64), across: f64, down: f64, angle: f64) -> Path {
    let end = Vector::new(across * angle.cos(), across * angle.sin());
    let radii = Vector::new(across, down);
    let mut path = Path::new();
    path.move_to(at(x, y) + end);
    path.arc_to(radii, angle, false, true, at(x - end.x, y - end.y));
    path.arc_to(radii, angle, false, true, at(x, y) + end);
    path.close();
    path
}

/// The part of a circle round zero from the angle `from` to `to`, clockwise
/// from the right.
pub(super) fn arc(radius: f64, from: f64, to: f64) -> Path {
    let on = |angle: f64| at(angle.cos() * radius, angle.sin() * radius);
    let mut path = Path::new();
    path.move_to(on(from));
    // Two arcs, since one can't go more than half way round.
    for end in [f64::midpoint(from, to), to] {
        path.arc_to(Vector::new(radius, radius), 0.0, false, true, on(end));
    }
    path
}

/// These colors at even distances, with their places from 0 to 1.
fn even(colors: &[Color]) -> Vec<(f64, Color)> {
    let last = (colors.len() - 1).max(1) as f64;
    colors.iter().enumerate().map(|(number, &color)| (number as f64 / last, color)).collect()
}

/// A gradient of `colors` along the line from one place to another.
pub(super) fn along(from: (f64, f64), to: (f64, f64), colors: &[Color]) -> Gradient {
    Gradient::linear(at(from.0, from.1), at(to.0, to.1), even(colors))
}

/// A gradient of `colors` from `(x, y)` out.
pub(super) fn round((x, y): (f64, f64), radius: f64, colors: &[Color]) -> Gradient {
    Gradient::radial(at(x, y), radius, even(colors))
}

pub(super) fn disc(
    painter: &mut Painter<'_>,
    (x, y): (f64, f64),
    radius: f64,
    paint: impl Into<dukui::render::Paint>,
) {
    painter.fill(&Circle::new(at(x, y), radius), paint);
}

/// A line of `width` with round ends and corners.
pub(super) fn line(width: f64) -> StrokeStyle {
    StrokeStyle::new(width).cap(Cap::Round).join(Join::Round)
}

/// Light round `(x, y)`: a third of it is left half way out.
pub(super) fn shine(
    painter: &mut Painter<'_>,
    (x, y): (f64, f64),
    radius: f64,
    color: Color,
    strength: f32,
) {
    let lit = [strength, strength * 0.35, 0.0].map(|alpha| color.with_alpha(alpha));
    disc(painter, (x, y), radius, round((x, y), radius, &lit));
}

/// How large a unit of the field is and what a pixel of the screen is, for
/// which sprites are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grain {
    /// Logical pixels in a unit.
    pub(super) unit: f64,
    /// Device pixels in a logical one.
    pub(super) scale: f64,
}

impl Grain {
    /// A sprite that reaches `across` and `down` units from its middle, which
    /// is zero for `draw`.
    pub(super) fn sprite(
        self,
        (across, down): (f64, f64),
        draw: impl FnOnce(&mut Painter<'_>),
    ) -> Sprite {
        let middle = Vector::new(across * self.unit, down * self.unit);
        let whole = Size::new(2.0 * middle.x, 2.0 * middle.y);
        let units = Transform::scale(self.unit).then(&Transform::translate(middle));
        Sprite::draw(whole, self.scale, |painter| painter.transform(units, draw))
    }

    /// Light of `radius` units.
    pub(super) fn light(self, radius: f64, color: Color, strength: f32) -> Sprite {
        self.sprite((radius, radius), |painter| shine(painter, (0.0, 0.0), radius, color, strength))
    }
}

/// The rectangle that begins at zero.
pub(super) fn whole(size: Size) -> Rect {
    Rect::new(at(0.0, 0.0), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dice_fall_the_same_from_the_same_seed_and_stay_below_one() {
        let throws = |seed| {
            let mut dice = Dice::new(seed);
            (0..1000).map(|_| dice.part()).collect::<Vec<f64>>()
        };
        assert_eq!(throws(33), throws(33));
        assert_ne!(throws(33), throws(34));
        assert!(throws(33).iter().all(|part| (0.0..1.0).contains(part)));
    }
}
