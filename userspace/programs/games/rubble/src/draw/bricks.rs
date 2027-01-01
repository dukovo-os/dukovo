// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bricks: six materials, each told from the others by what is on it and not
//! by its color alone, and the crack of the two that take two hits.

use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::kit::{BLACK, Dice, WHITE, polygon};
use super::look::{Contrast, Look, Palette, Shades};
use crate::rules::Brick;
use crate::walls::Material;

/// The specks on a brick of clay, sandstone or stone.
const SPECKS: usize = 9;
/// A brick with less than this many pixels for each of the field's lengths
/// has none of what is too small to be seen.
const FINE: f64 = 0.35;

/// Draws `brick` in `place`, with `unit` pixels for each of the field's
/// lengths. `seed` strews its specks.
pub(crate) fn brick(
    painter: &mut Painter<'_>,
    look: Look,
    place: Rect,
    unit: f64,
    brick: Brick,
    seed: u64,
) {
    match look {
        Look::Contrast(contrast) => outlined(painter, contrast, place, unit, brick),
        Look::Colors(palette) if brick.material == Material::Glass => {
            pane(painter, palette, place, unit);
        }
        Look::Colors(palette) => solid(painter, palette, place, unit, brick, seed),
    }
}

/// A point of `place` by the parts of its width and height.
fn part(place: Rect, x: f64, y: f64) -> Point {
    place.origin + Vector::new(place.width() * x, place.height() * y)
}

fn solid(
    painter: &mut Painter<'_>,
    palette: &Palette,
    place: Rect,
    unit: f64,
    brick: Brick,
    seed: u64,
) {
    let shades = palette.brick(brick.material);
    let [lit, own, shaded] = shades;
    let body = RoundedRect::new(place.inset(0.8 * unit), 2.6 * unit);
    let down = [(0.0, lit), (0.5, own), (1.0, Color::mix(own, shaded, 0.45))];
    painter.fill(&body, Gradient::linear(part(place, 0.0, 0.0), part(place, 0.0, 1.0), down));
    if unit >= FINE {
        let face = RoundedRect::new(place.inset(1.5 * unit), 2.0 * unit);
        painter.clip(&face, |painter| match brick.material {
            Material::Iron => rivets(painter, place, unit),
            _ => specks(painter, place, unit, shades, seed),
        });
    } else if brick.material == Material::Iron {
        let band = Rect::new(place.origin, Size::new(place.width(), place.height() * 0.4));
        painter.fill(&band.inset(unit), WHITE.with_alpha(0.14));
    }
    if brick.cracked {
        let dark = Color::mix(shaded, BLACK, 0.5).with_alpha(0.9);
        painter.clip(&body, |painter| {
            painter.stroke(&crack(place), dark, &StrokeStyle::new(1.2 * unit));
        });
    }
    let edge = Color::mix(shaded, BLACK, 0.45).with_alpha(0.95);
    painter.stroke(&body, edge, &StrokeStyle::new(1.2 * unit));
}

/// The grain of a brick and the light on its upper half.
fn specks(painter: &mut Painter<'_>, place: Rect, unit: f64, [_, _, shaded]: Shades, seed: u64) {
    let mut dice = Dice::new(seed);
    for number in 0..SPECKS {
        let at = part(place, dice.part(), dice.part());
        let color = if number % 2 == 1 { shaded.with_alpha(0.32) } else { WHITE.with_alpha(0.28) };
        painter.fill(&Circle::new(at, (0.5 + dice.part() * 1.1) * unit), color);
    }
    let upper = Rect::new(place.origin, Size::new(place.width(), place.height() * 0.42));
    painter.fill(&upper, WHITE.with_alpha(0.13));
    let line = place.origin + Vector::new(2.0 * unit, 2.0 * unit);
    let line = Rect::new(line, Size::new(place.width() - 4.0 * unit, 1.6 * unit));
    painter.fill(&line, WHITE.with_alpha(0.34));
}

/// The band of light and the four rivets of iron.
fn rivets(painter: &mut Painter<'_>, place: Rect, unit: f64) {
    let band = place.origin + Vector::new(0.0, 2.0 * unit);
    let band = Rect::new(band, Size::new(place.width(), place.height() * 0.34));
    painter.fill(&band, WHITE.with_alpha(0.14));
    let inner = place.inset(5.0 * unit);
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let at = part(inner, x, y);
        painter.fill(&Circle::new(at, 1.9 * unit), Color::rgb8(0x10, 0x15, 0x1C));
        let lit = at + Vector::new(-0.4 * unit, -0.5 * unit);
        painter.fill(&Circle::new(lit, 1.2 * unit), Color::rgb8(0xB9, 0xC4, 0xD2));
    }
}

/// A pane of glass, through which the place shows.
fn pane(painter: &mut Painter<'_>, palette: &Palette, place: Rect, unit: f64) {
    let [lit, own, _] = palette.brick(Material::Glass);
    let body = RoundedRect::new(place.inset(unit), 3.0 * unit);
    let across = [
        (0.0, Color::mix(lit, own, 0.25).with_alpha(0.55)),
        (0.5, own.with_alpha(0.22)),
        (1.0, Color::mix(lit, own, 0.4).with_alpha(0.45)),
    ];
    painter.fill(&body, Gradient::linear(part(place, 0.0, 0.0), part(place, 1.0, 1.0), across));
    let edge = 2.0 * unit / place.height();
    for ([from, to, from_low, to_low], light) in
        [([0.16, 0.32, 0.20, 0.08], 0.45), ([0.40, 0.45, 0.33, 0.28], 0.3)]
    {
        let band = [(from, edge), (to, edge), (from_low, 1.0 - edge), (to_low, 1.0 - edge)];
        let band = band.map(|(x, y)| part(place, x, y));
        painter.fill(&polygon(&band), WHITE.with_alpha(light));
    }
    painter.stroke(&body, lit.with_alpha(0.95), &StrokeStyle::new(1.3 * unit));
}

/// The crack of a brick that was hit once.
fn crack(place: Rect) -> Path {
    let mut path = Path::new();
    path.move_to(part(place, 0.30, 0.0));
    for (x, y) in [(0.42, 0.34), (0.34, 0.60), (0.52, 1.0)] {
        path.line_to(part(place, x, y));
    }
    path.move_to(part(place, 0.42, 0.34));
    path.line_to(part(place, 0.66, 0.46));
    path.line_to(part(place, 0.82, 0.20));
    path
}

/// A brick in high contrast: clay is plain, sandstone has dots, stone a thick
/// edge, mossy stone a plus too, glass slanted lines, and iron is full with a
/// cross.
fn outlined(
    painter: &mut Painter<'_>,
    Contrast { ground, ink, mark }: Contrast,
    place: Rect,
    unit: f64,
    Brick { material, cracked }: Brick,
) {
    let body = RoundedRect::new(place.inset(2.0 * unit), 2.0 * unit);
    painter.fill(&body, if material == Material::Iron { ink } else { ground });
    let is_thick = matches!(material, Material::Stone | Material::MossyStone);
    let edge = if is_thick { 4.0 } else { 2.0 };
    painter.stroke(&body, ink, &StrokeStyle::new(edge * unit));
    let middle = part(place, 0.5, 0.5);
    let by = |x: f64, y: f64| middle + Vector::new(x * unit, y * unit);
    let mut lines = Path::new();
    match material {
        Material::Clay | Material::Stone => {}
        Material::Sandstone => {
            for x in [0.3, 0.5, 0.7] {
                painter.fill(&Circle::new(part(place, x, 0.5), 2.0 * unit), ink);
            }
        }
        Material::MossyStone => {
            let plus = [(-5.0, -1.5, 10.0, 3.0), (-1.5, -5.0, 3.0, 10.0)];
            for (x, y, width, height) in plus {
                let bar = Rect::new(by(x, y), Size::new(width * unit, height * unit));
                painter.fill(&bar, mark);
            }
        }
        Material::Glass => {
            let down = place.height() / 2.0 / unit - 3.0;
            for x in [0.3, 0.5, 0.7] {
                let at = (x - 0.5) * place.width() / unit;
                lines.move_to(by(at + 4.0, -down));
                lines.line_to(by(at - 4.0, down));
            }
            painter.stroke(&lines, ink, &StrokeStyle::new(1.5 * unit));
        }
        Material::Iron => {
            let inner = place.inset(6.0 * unit);
            for (from, to) in [((0.0, 0.0), (1.0, 1.0)), ((1.0, 0.0), (0.0, 1.0))] {
                lines.move_to(part(inner, from.0, from.1));
                lines.line_to(part(inner, to.0, to.1));
            }
            painter.stroke(&lines, ground, &StrokeStyle::new(2.0 * unit));
        }
    }
    if cracked {
        let mut crack = Path::new();
        crack.move_to(by(-6.0, 2.0 - place.height() / 2.0 / unit));
        crack.line_to(middle);
        crack.line_to(by(-4.0, place.height() / 2.0 / unit - 2.0));
        painter.stroke(&crack, ink, &StrokeStyle::new(2.0 * unit));
    }
}
