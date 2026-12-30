// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The night sky behind everything: its lights, its far stars and the
//! planet's edge below. It is drawn once for a size and a stage; only the
//! few near stars of the play field drift.

use dukui::layout::{Circle, Rect, Size};
use dukui::render::Painter;
use dukui::style::{Color, Gradient};

use super::look::{Palette, Sky};
use super::pen::{Dice, along, at, disc, ellipse, line, round, shine, whole};

/// The most far stars, however large the window is.
const MOST_STARS: u32 = 8_000;
/// The near stars that stand still in a picture.
const STILL: u32 = 7;
/// The most near stars that drift, and the pixels for each.
const MOST_DRIFTING: f64 = 24.0;
const ROOM: f64 = 55_000.0;

/// How many near stars drift over a view, so that they are as dense in any.
pub(super) fn drifting(view: Size) -> usize {
    (view.width * view.height / ROOM).ceil().clamp(1.0, MOST_DRIFTING) as usize
}

/// Where the planet is: its middle and its radius, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Planet {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) radius: f64,
}

impl Planet {
    /// Its edge along the foot of a view.
    pub(crate) fn below(view: Size) -> Planet {
        // It stays flat under a wide view.
        let radius = 1.12 * view.height.max(view.width * 0.7);
        Planet { x: view.width / 2.0, y: 0.9 * view.height + radius, radius }
    }
}

/// Paints the sky of `colors` over `view`. The near stars that stand still
/// are drawn if `still`.
pub(crate) fn paint(
    painter: &mut Painter<'_>,
    palette: &Palette,
    colors: &Sky,
    view: Size,
    (seed, planet, still): (u32, Option<Planet>, bool),
) {
    let (width, height) = (view.width, view.height);
    let mut dice = Dice::new(seed);
    painter.fill(&whole(view), along((0.0, 0.0), (0.0, height), &colors[..2]));
    for number in 0..16_u32 {
        let along = f64::from(number) / 15.0;
        let x = width * (0.05 + along * 0.95) + (dice.part() - 0.5) * width * 0.2;
        let y = height * (0.78 - along * 0.62) + (dice.part() - 0.5) * height * 0.25;
        let radius = width.max(height) * (0.12 + dice.part() * 0.22);
        let color = colors[2 + dice.below(3)];
        let fades = [0.24, 0.085, 0.0].map(|alpha| color.with_alpha(alpha));
        disc(painter, (x, y), radius, round((x, y), radius, &fades));
    }
    far_stars(painter, palette, view, &mut dice);
    if still {
        for _ in 0..STILL {
            let place = (dice.part() * width, dice.part() * height * 0.8);
            near_star(painter, palette, place, 3.0 + dice.part() * 4.0);
        }
    }
    if let Some(planet) = planet {
        paint_planet(painter, palette, colors, planet, &mut dice);
    }
}

fn far_stars(painter: &mut Painter<'_>, palette: &Palette, view: Size, dice: &mut Dice) {
    let count = ((view.width * view.height / 1500.0).ceil() as u32).min(MOST_STARS);
    for _ in 0..count {
        let size = dice.part();
        let place = (dice.part() * view.width, dice.part() * view.height);
        let radius = if size < 0.8 { 0.35 + size * 0.5 } else { 0.9 + size * 0.4 };
        let color = if size > 0.9 { palette.stars.warm } else { palette.stars.cold };
        let strength = (0.25 + dice.part() * 0.6) as f32;
        disc(painter, place, radius, color.with_alpha(strength));
    }
}

/// A star that is near enough to have rays of `reach`.
pub(super) fn near_star(
    painter: &mut Painter<'_>,
    palette: &Palette,
    (x, y): (f64, f64),
    reach: f64,
) {
    shine(painter, (x, y), reach * 2.2, palette.stars.near, 0.5);
    let ray = palette.line.white.with_alpha(0.75);
    let rays = [
        Rect::new(at(x - reach, y - 0.35), Size::new(2.0 * reach, 0.7)),
        Rect::new(at(x - 0.35, y - reach), Size::new(0.7, 2.0 * reach)),
    ];
    for shape in rays {
        painter.fill(&shape, ray);
    }
}

fn paint_planet(
    painter: &mut Painter<'_>,
    palette: &Palette,
    colors: &Sky,
    Planet { x, y, radius }: Planet,
    dice: &mut Dice,
) {
    let white = palette.line.white;
    // The light over its edge; within the edge the planet hides it.
    let far = radius * 1.16;
    let edge = radius / far;
    let light = colors[4];
    let fades =
        [(edge, light.with_alpha(0.30)), (edge + (1.0 - edge) * 0.4, light.with_alpha(0.12))];
    let glow = Gradient::radial(at(x, y), far, [fades[0], fades[1], (1.0, light.with_alpha(0.0))]);
    disc(painter, (x, y), far, glow);
    let globe = Circle::new(at(x, y), radius);
    let day = [Color::mix(light, white, 0.45), colors[2], colors[0]];
    painter.clip(&globe, |painter| {
        let (from, to) = ((x, y - radius), (x + radius * 0.3, y - radius * 0.35));
        painter.fill(&globe, along(from, to, &day));
        for band in 0..9_u32 {
            let aside = (dice.part() - 0.5) * radius;
            let across = radius * (0.4 + dice.part() * 0.6);
            let down = y - radius + radius * (0.05 + f64::from(band) * 0.055);
            let shape = ellipse((x + aside, down), across, radius * 0.012 + 2.0, -0.06);
            let color = if band % 2 == 1 { white } else { colors[3] };
            painter.fill(&shape, color.with_alpha(0.16));
        }
    });
    painter.stroke(&globe, palette.stars.rim.with_alpha(0.75), &line(1.6));
}
