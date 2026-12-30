// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What flies: the ship, the four kinds of drones, bolts, shots and the
//! capsules, each drawn round zero in the field's units. What is wide in a
//! drawing here says nothing: the rules' sizes are in `rules`.

use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, Transform};
use dukui::style::Color;

use super::look::{Contrast, Drones, Palette, Powers, ShipColors};
use super::pen::{along, at, corners, disc, ellipse, hexagon, line, mirrored, round, shine};
use crate::rules::{Kind, Power};

/// How far a drone reaches from its middle.
pub(super) const REACH: f64 = 15.0;

/// The corners of a Dart, its point down.
const DART: [(f64, f64); 6] =
    [(0.0, 14.0), (-15.0, -10.0), (-6.0, -6.0), (0.0, -13.0), (6.0, -6.0), (15.0, -10.0)];
const KITE: [(f64, f64); 4] = [(0.0, 15.0), (-12.0, 0.0), (0.0, -15.0), (12.0, 0.0)];
const WING: [(f64, f64); 5] = [(6.0, 2.0), (27.0, 17.0), (28.0, 23.0), (10.0, 19.0), (5.0, 20.0)];
const TIP: [(f64, f64); 3] = [(27.0, 17.0), (28.0, 23.0), (25.0, 9.0)];

/// The hull of the ship, its nose up.
fn hull() -> Path {
    let mut path = Path::new();
    path.move_to(at(0.0, -27.0));
    path.cubic_to(at(7.0, -16.0), at(9.0, 2.0), at(8.0, 20.0));
    path.line_to(at(-8.0, 20.0));
    path.cubic_to(at(-9.0, 2.0), at(-7.0, -16.0), at(0.0, -27.0));
    path.close();
    path
}

/// The outline of a drone of `kind`, its point down.
pub(super) fn drone_shape(kind: Kind) -> Path {
    match kind {
        Kind::Dart => corners(&DART),
        Kind::Kite => corners(&KITE),
        Kind::Seed => {
            let mut path = Path::new();
            path.move_to(at(0.0, -15.0));
            path.cubic_to(at(15.0, -8.0), at(13.0, 12.0), at(0.0, 15.0));
            path.cubic_to(at(-13.0, 12.0), at(-15.0, -8.0), at(0.0, -15.0));
            path.close();
            path
        }
        Kind::Prism => corners(&hexagon((0.0, 0.0), REACH, 0.0)),
    }
}

/// Where the light of the ship's engines is and how far it reaches.
pub(super) const ENGINES: ((f64, f64), f64) = ((0.0, 30.0), 26.0);

/// How strong it is.
pub(super) const ENGINES_SHINE: f32 = 0.7;

pub(super) fn ship(painter: &mut Painter<'_>, colors: &ShipColors, edge: Color) {
    let [white, middle, end] = colors.flame;
    for side in [-7.0, 7.0] {
        let mut flame = Path::new();
        flame.move_to(at(side - 3.4, 19.0));
        flame.quad_to(at(side, 46.0), at(side + 3.4, 19.0));
        let fades = [white, middle, end.with_alpha(0.0)];
        painter.fill(&flame, along((0.0, 19.0), (0.0, 40.0), &fades));
    }
    let left = along((-28.0, 0.0), (0.0, 0.0), &colors.left);
    let right = along((28.0, 0.0), (0.0, 0.0), &colors.right);
    for (wing, paint) in [(corners(&mirrored(&WING)), left), (corners(&WING), right)] {
        painter.fill(&wing, paint);
        painter.stroke(&wing, edge, &line(1.2));
    }
    for tip in [corners(&mirrored(&TIP)), corners(&TIP)] {
        painter.fill(&tip, colors.tip);
        painter.stroke(&tip, edge, &line(1.0));
    }
    let hull = hull();
    painter.fill(&hull, along((-9.0, 0.0), (9.0, 0.0), &colors.hull));
    painter.stroke(&hull, edge, &line(1.2));
    let glass = ellipse((0.0, -12.0), 3.4, 7.0, 0.0);
    painter.fill(&glass, along((0.0, -19.0), (0.0, -5.0), &colors.glass));
    painter.stroke(&glass, edge, &line(0.9));
    core(painter, colors, edge);
}

/// The spot of the ship that can be hit, which is the brightest of it.
fn core(painter: &mut Painter<'_>, colors: &ShipColors, edge: Color) {
    let [white, light] = colors.core;
    disc(painter, (0.0, 0.0), 5.6, edge);
    disc(painter, (0.0, 0.0), 4.6, light);
    disc(painter, (0.0, 0.0), 2.6, white);
}

/// The ship's wings and hull in one shape.
pub(super) fn ship_plain(painter: &mut Painter<'_>, ink: Color, ground: Color, mark: Color) {
    let shape = [(0.0, -28.0), (10.0, 8.0), (28.0, 20.0), (0.0, 16.0), (-28.0, 20.0), (-10.0, 8.0)];
    painter.fill(&corners(&shape), ink);
    disc(painter, (0.0, 0.0), 6.0, ground);
    disc(painter, (0.0, 0.0), 4.0, mark);
}

/// The shield round the ship.
pub(super) fn shield(painter: &mut Painter<'_>, color: Color) {
    let circle = Circle::new(at(0.0, 0.0), 37.0);
    let fades = [0.0, 0.03, 0.30].map(|alpha| color.with_alpha(alpha));
    painter.fill(&circle, round((0.0, 0.0), 37.0, &fades));
    painter.stroke(&circle, color.with_alpha(0.85), &line(1.5));
}

/// How far the light round a drone of `kind` reaches, which is past all else
/// of it.
pub(super) fn drone_light(kind: Kind) -> f64 {
    match kind {
        Kind::Dart | Kind::Kite => 22.0,
        Kind::Seed => 24.0,
        Kind::Prism => 28.0,
    }
}

pub(super) fn drone(painter: &mut Painter<'_>, colors: &Drones, kind: Kind, edge: Color) {
    let strength = match kind {
        Kind::Dart | Kind::Kite => 0.35,
        Kind::Seed => 0.4,
        Kind::Prism => 0.5,
    };
    shine(painter, (0.0, 0.0), drone_light(kind), colors.light(kind), strength);
    let shape = drone_shape(kind);
    match kind {
        Kind::Dart => {
            painter.fill(&shape, along((0.0, -13.0), (0.0, 14.0), &colors.dart[..3]));
            painter.stroke(&shape, edge, &line(1.2));
            let inside = corners(&[(0.0, 9.0), (-3.4, -3.0), (3.4, -3.0)]);
            painter.fill(&inside, colors.heart);
            painter.stroke(&inside, edge, &line(0.8));
            disc(painter, (0.0, -3.5), 2.0, Color::rgb8(255, 255, 255));
        }
        Kind::Kite => {
            painter.fill(&shape, along((-12.0, -15.0), (12.0, 15.0), &colors.kite[..3]));
            painter.stroke(&shape, edge, &line(1.2));
            for spar in [[(0.0, -14.0), (0.0, 14.0)], [(-11.0, 0.0), (11.0, 0.0)]] {
                painter.stroke(&corners(&spar), edge.with_alpha(0.6), &line(1.0));
            }
            disc(painter, (0.0, 0.0), 3.8, edge);
            disc(painter, (0.0, 0.0), 2.6, colors.heart);
        }
        Kind::Seed => seed(painter, colors, &shape, edge),
        Kind::Prism => {
            let around = hexagon((0.0, 0.0), REACH, 0.0);
            for (number, color) in colors.prism.into_iter().enumerate() {
                let next = around[(number + 1) % around.len()];
                painter.fill(&corners(&[around[number], next, (0.0, 0.0)]), color);
            }
            painter.stroke(&shape, edge, &line(1.4));
            disc(painter, (0.0, 0.0), 4.6, edge);
            disc(painter, (0.0, 0.0), 3.2, colors.heart);
        }
    }
}

fn seed(painter: &mut Painter<'_>, colors: &Drones, shape: &Path, edge: Color) {
    for side in [-1.0, 1.0] {
        let mut feeler = Path::new();
        feeler.move_to(at(side * 3.0, -13.0));
        feeler.quad_to(at(side * 6.0, -20.0), at(side * 11.0, -19.0));
        painter.stroke(&feeler, colors.seed[0], &line(1.4));
    }
    painter.fill(shape, round((-3.0, -5.0), 20.0, &colors.seed[..3]));
    painter.stroke(shape, edge, &line(1.2));
    for side in [-5.5, 5.5] {
        painter.fill(&ellipse((side, 1.0), 2.6, 3.4, 0.0), edge);
        disc(painter, (side * 0.9, 0.0), 1.1, Color::rgb8(255, 255, 255));
    }
}

/// The cracks in a Prism that has taken a hit.
pub(super) fn cracks(painter: &mut Painter<'_>, color: Color) {
    for crack in [
        [(-13.0, -4.0), (-6.0, -1.5), (-7.5, 5.0), (0.0, 12.0)],
        [(6.0, -12.0), (4.0, -5.0), (9.0, 1.0), (13.5, 2.0)],
    ] {
        let mut path = Path::new();
        path.move_to(at(crack[0].0, crack[0].1));
        for (x, y) in &crack[1..] {
            path.line_to(at(*x, *y));
        }
        painter.stroke(&path, color, &line(2.0));
    }
}

/// A bolt, without its light.
pub(super) fn bolt(painter: &mut Painter<'_>, color: Color) {
    let shape = RoundedRect::new(Rect::new(at(-1.9, -10.0), Size::new(3.8, 20.0)), 1.9);
    let fades = [Color::rgb8(255, 255, 255), color, color.with_alpha(0.15)];
    painter.fill(&shape, along((0.0, -10.0), (0.0, 10.0), &fades));
}

/// The outline of a shot.
pub(super) fn shot_shape(far: f64) -> Path {
    corners(&[(0.0, -7.0 * far), (4.5 * far, 0.0), (0.0, 7.0 * far), (-4.5 * far, 0.0)])
}

/// A shot. Its light is laid over what is behind it and doesn't fall on it:
/// it tells the shot from what is as bright, such as a boss's core.
pub(super) fn shot(painter: &mut Painter<'_>, colors: &Drones) {
    shine(painter, (0.0, 0.0), 15.0, colors.shot, 0.8);
    let shape = shot_shape(1.0);
    painter.fill(&shape, colors.heart);
    painter.stroke(&shape, colors.shot, &line(1.6));
}

/// The sign of a power within `far` of zero.
fn sign(power: Power, far: f64) -> Vec<Path> {
    let open = |places: &[(f64, f64)]| {
        let mut path = Path::new();
        for (number, (x, y)) in places.iter().enumerate() {
            let place = at(x * far, y * far);
            if number == 0 { path.move_to(place) } else { path.line_to(place) }
        }
        path
    };
    let place = |x: f64, y: f64| at(x * far, y * far);
    match power {
        Power::Twin => [-0.4, 0.4].map(|x| open(&[(x, 0.8), (x, -0.8)])).into_iter().collect(),
        Power::Fan => [0.0, -0.8, 0.8]
            .map(|x: f64| open(&[(0.0, 0.8), (x, if x.abs() > 0.0 { -0.6 } else { -0.9 })]))
            .into_iter()
            .collect(),
        Power::Rapid => [-0.5, 0.1, 0.7]
            .map(|y| open(&[(-0.7, y + 0.25), (0.0, y - 0.35), (0.7, y + 0.25)]))
            .into_iter()
            .collect(),
        Power::Shield => {
            let mut path = open(&[(0.0, -1.0), (0.8, -0.55)]);
            path.quad_to(place(0.8, 0.5), place(0.0, 1.0));
            path.quad_to(place(-0.8, 0.5), place(-0.8, -0.55));
            path.close();
            vec![path]
        }
        Power::Life => {
            let mut path = Path::new();
            path.move_to(place(0.0, 0.8));
            path.cubic_to(place(-1.5, -0.2), place(-0.6, -1.2), place(0.0, -0.35));
            path.cubic_to(place(0.6, -1.2), place(1.5, -0.2), place(0.0, 0.8));
            path.close();
            vec![path]
        }
    }
}

/// A capsule, 38 units wide and 22 high, with its light if `glows`.
pub(super) fn capsule(painter: &mut Painter<'_>, colors: &Powers, power: Power, glows: bool) {
    let (color, white) = (colors.of(power), Color::rgb8(255, 255, 255));
    if glows {
        shine(painter, (0.0, 0.0), 30.0, color, 0.4);
    }
    let shape = RoundedRect::new(Rect::new(at(-19.0, -11.0), Size::new(38.0, 22.0)), 11.0);
    let faces = [
        Color::mix(color, white, 0.55),
        Color::mix(color, colors.shade, 0.25),
        Color::mix(color, colors.shade, 0.62),
    ];
    painter.fill(&shape, along((0.0, -11.0), (0.0, 11.0), &faces));
    painter.stroke(&shape, Color::mix(color, white, 0.6), &line(1.4));
    let signs = sign(power, 6.2);
    for (paint, width) in [(Color::rgb8(0, 0, 0).with_alpha(0.55), 4.0), (white, 2.0)] {
        for part in &signs {
            painter.stroke(part, paint, &line(width));
        }
    }
}

pub(super) fn capsule_plain(painter: &mut Painter<'_>, ink: Color, ground: Color, power: Power) {
    let shape = RoundedRect::new(Rect::new(at(-18.0, -11.0), Size::new(36.0, 22.0)), 11.0);
    painter.fill(&shape, ground);
    painter.stroke(&shape, ink, &line(2.0));
    for part in sign(power, 6.2) {
        painter.stroke(&part, ink, &line(2.4));
    }
}

/// The ship as a small picture for a page or the strip, whose middle is at
/// `middle` and whose units are `size` logical pixels.
pub(crate) fn ship_picture(painter: &mut Painter<'_>, palette: &Palette, middle: Point, size: f64) {
    pictured(painter, middle, size, |painter| {
        shine(painter, ENGINES.0, ENGINES.1, palette.ship.light, ENGINES_SHINE);
        ship(painter, &palette.ship, palette.line.edge);
    });
}

pub(crate) fn drone_picture(
    painter: &mut Painter<'_>,
    palette: &Palette,
    kind: Kind,
    middle: Point,
    size: f64,
) {
    pictured(painter, middle, size, |painter| {
        drone(painter, &palette.drones, kind, palette.line.edge);
    });
}

pub(crate) fn capsule_picture(
    painter: &mut Painter<'_>,
    palette: &Palette,
    power: Power,
    middle: Point,
    size: f64,
) {
    pictured(painter, middle, size, |painter| {
        capsule(painter, &palette.powers, power, false);
    });
}

/// The ship as a small picture in high contrast.
pub(crate) fn plain_ship(painter: &mut Painter<'_>, colors: Contrast, middle: Point, size: f64) {
    let Contrast { ground, ink, mark } = colors;
    pictured(painter, middle, size, |painter| ship_plain(painter, ink, ground, mark));
}

/// A drone that dives as a small picture in high contrast.
pub(crate) fn plain_drone(
    painter: &mut Painter<'_>,
    colors: Contrast,
    kind: Kind,
    middle: Point,
    size: f64,
) {
    pictured(painter, middle, size, |painter| {
        painter.stroke(&drone_shape(kind), colors.mark, &line(3.0));
    });
}

/// Draws in units of `size` round `middle`.
pub(super) fn pictured(
    painter: &mut Painter<'_>,
    middle: Point,
    size: f64,
    draw: impl FnOnce(&mut Painter<'_>),
) {
    let to = Vector::new(middle.x, middle.y);
    painter.transform(Transform::scale(size).then(&Transform::translate(to)), draw);
}
