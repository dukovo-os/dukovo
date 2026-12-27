// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What moves in front of a wall: a ball, the paddle and the capsules, each
//! drawn at a place with `unit` pixels for each of the field's lengths.

use std::f64::consts::PI;

use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::kit::{BLACK, WHITE};
use super::look::{Look, Shades};
use crate::rules::Power;
use crate::rules::field::{BALL, CAPSULE_HEIGHT, CAPSULE_WIDTH, PADDLE_HEIGHT};

/// Where a capsule's color goes in its shade.
const DEEP: Color = Color::rgb8(0x10, 0x18, 0x28);
/// How far the lines of a capsule's sign reach from its middle.
const SIGN: f64 = 6.2;

/// A gradient straight down over `place`.
fn down(place: Rect, [top, middle, bottom]: Shades) -> Gradient {
    let to = place.origin + Vector::new(0.0, place.height());
    Gradient::linear(place.origin, to, [(0.0, top), (0.5, middle), (1.0, bottom)])
}

/// A rectangle of `width` by `height` of the field's lengths round `middle`.
fn round(middle: Point, width: f64, height: f64, unit: f64) -> Rect {
    let size = Size::new(width * unit, height * unit);
    Rect::new(middle + Vector::new(-size.width / 2.0, -size.height / 2.0), size)
}

/// Draws a ball with its middle `at`.
pub(crate) fn ball(painter: &mut Painter<'_>, look: Look, at: Point, unit: f64) {
    let radius = f64::from(BALL) * unit;
    let palette = match look {
        Look::Contrast(contrast) => {
            painter.fill(&Circle::new(at, radius + unit), contrast.mark);
            return;
        }
        Look::Colors(palette) => palette,
    };
    painter.fill(&Circle::new(at, radius + 1.2 * unit), palette.things.edge);
    let lit = at + Vector::new(-radius * 0.3, -radius * 0.35);
    let [middle, face, rim] = palette.things.ball;
    let face = Gradient::radial(lit, radius * 1.5, [(0.0, middle), (0.5, face), (1.0, rim)]);
    painter.fill(&Circle::new(at, radius), face);
}

/// Draws the paddle, `width` of the field's lengths wide, round `middle`.
pub(crate) fn paddle(painter: &mut Painter<'_>, look: Look, middle: Point, width: f64, unit: f64) {
    let height = f64::from(PADDLE_HEIGHT);
    let pill = |place: Rect| RoundedRect::new(place, place.height() / 2.0);
    let place = round(middle, width, height, unit);
    let palette = match look {
        Look::Contrast(contrast) => {
            painter.fill(&pill(place), contrast.ink);
            return;
        }
        Look::Colors(palette) => palette,
    };
    painter.fill(&pill(place.outset(1.5 * unit)), palette.things.edge);
    painter.fill(&pill(place), down(place, palette.things.paddle));
    let band = round(middle, width * 0.6, height - 3.2, unit);
    painter.fill(&RoundedRect::new(band, 4.0 * unit), down(place, palette.things.band));
    let shine = middle + Vector::new(0.0, (4.0 - height / 2.0) * unit);
    painter.fill(&pill(round(shine, width * 0.54, 2.4, unit)), WHITE.with_alpha(0.75));
}

/// Draws a capsule with `power` in it round `middle`.
pub(crate) fn capsule(
    painter: &mut Painter<'_>,
    look: Look,
    power: Power,
    middle: Point,
    unit: f64,
) {
    let place = round(middle, CAPSULE_WIDTH.into(), CAPSULE_HEIGHT.into(), unit);
    let body = RoundedRect::new(place, place.height() / 2.0);
    let sign = sign(power, middle, SIGN * unit);
    match look {
        Look::Contrast(contrast) => {
            painter.fill(&body, contrast.ground);
            painter.stroke(&body, contrast.mark, &StrokeStyle::new(2.5 * unit));
            painter.stroke(&sign, contrast.ink, &StrokeStyle::new(2.0 * unit));
        }
        Look::Colors(palette) => {
            let color = palette.power(power);
            let shades = [
                Color::mix(color, WHITE, 0.55),
                Color::mix(color, DEEP, 0.25),
                Color::mix(color, DEEP, 0.62),
            ];
            painter.fill(&body, down(place, shades));
            painter.stroke(&body, Color::mix(color, WHITE, 0.6), &StrokeStyle::new(1.4 * unit));
            painter.stroke(&sign, BLACK.with_alpha(0.55), &StrokeStyle::new(4.0 * unit));
            painter.stroke(&sign, WHITE, &StrokeStyle::new(2.0 * unit));
        }
    }
}

/// The lines by which a power is known without its color: arrows to both
/// sides, a clock, three balls, a cup and a heart.
pub(crate) fn sign(power: Power, middle: Point, size: f64) -> Path {
    let at = |x: f64, y: f64| middle + Vector::new(x * size, y * size);
    let mut path = Path::new();
    let mut line = |points: &[(f64, f64)]| {
        for (number, &(x, y)) in points.iter().enumerate() {
            if number == 0 { path.move_to(at(x, y)) } else { path.line_to(at(x, y)) }
        }
    };
    match power {
        Power::Wide => {
            line(&[(-1.0, 0.0), (1.0, 0.0)]);
            line(&[(-0.5, -0.5), (-1.0, 0.0), (-0.5, 0.5)]);
            line(&[(0.5, -0.5), (1.0, 0.0), (0.5, 0.5)]);
        }
        Power::Easy => {
            line(&[(0.0, -0.5), (0.0, 0.0), (0.4, 0.25)]);
            circle(&mut path, middle, size * 0.85);
        }
        Power::Triple => {
            for (x, y) in [(-0.7, 0.4), (0.7, 0.4), (0.0, -0.6)] {
                circle(&mut path, at(x, y), size * 0.32);
            }
        }
        Power::Catch => {
            path.move_to(at(-0.8, -0.6));
            path.line_to(at(-0.8, -0.1));
            let radii = Vector::new(size * 0.8, size * 0.8);
            path.arc_to(radii, PI, false, false, at(0.8, -0.1));
            path.line_to(at(0.8, -0.6));
        }
        Power::Life => {
            path.move_to(at(0.0, 0.8));
            path.cubic_to(at(-1.5, -0.2), at(-0.6, -1.2), at(0.0, -0.35));
            path.cubic_to(at(0.6, -1.2), at(1.5, -0.2), at(0.0, 0.8));
        }
    }
    path
}

fn circle(path: &mut Path, middle: Point, radius: f64) {
    let radii = Vector::new(radius, radius);
    let (left, right) = (middle + Vector::new(-radius, 0.0), middle + Vector::new(radius, 0.0));
    path.move_to(right);
    path.arc_to(radii, PI, false, true, left);
    path.arc_to(radii, PI, false, true, right);
}
