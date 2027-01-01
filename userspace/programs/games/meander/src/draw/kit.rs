// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures the garden is put together from, each drawn once for a size
//! of cell and a palette, and kept: squares of ground, tufts of leaves,
//! flowers, berries and lamps.

use std::f64::consts::TAU;

use dukui::Random;

use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, Pose, Sprite, StrokeStyle, Transform};
use dukui::style::{Color, Gradient};

use super::field::Field;
use super::look::Palette;

/// How many ground squares of each green there are, and how many tufts of
/// leaves: enough that no eye finds the pattern.
const SQUARES: usize = 12;
const TUFTS: usize = 8;

/// The leaves of a hedge's cell, and how far they reach out of it, in the
/// drawing's pixels.
const LEAVES: u32 = 30;
const REACH: f64 = 5.0;

const WHITE: Color = Color::rgb8(255, 255, 255);
const BLACK: Color = Color::rgb8(0, 0, 0);

/// A lit fraction of white.
pub(super) fn white(alpha: f32) -> Color {
    WHITE.with_alpha(alpha)
}

/// A shade of black.
pub(super) fn black(alpha: f32) -> Color {
    BLACK.with_alpha(alpha)
}

/// Numbers from 0 to 1 for how something looks, which never touch a game.
pub(super) struct Dice(Random);

impl Dice {
    pub(super) fn new(seed: u64) -> Dice {
        Dice(Random::from_seed(seed))
    }

    pub(super) fn part(&mut self) -> f64 {
        f64::from(self.0.below(1 << 16)) / f64::from(1 << 16)
    }

    pub(super) fn below(&mut self, count: usize) -> usize {
        self.0.below(count as u32) as usize
    }
}

/// An ellipse round `middle`, turned by `angle`.
pub(super) fn ellipse(middle: Point, radii: Vector, angle: f64) -> Path {
    let end = Vector::new(radii.x * angle.cos(), radii.x * angle.sin());
    let (from, to) = (middle + end, middle + Vector::new(-end.x, -end.y));
    let mut path = Path::new();
    path.move_to(from);
    path.arc_to(radii, angle, false, true, to);
    path.arc_to(radii, angle, false, true, from);
    path.close();
    path
}

/// A gradient round `middle` from a lit to a shaded color.
pub(super) fn round(middle: Point, radius: f64, [lit, own, shaded]: [Color; 3]) -> Gradient {
    Gradient::radial(middle, radius, [(0.0, lit), (0.5, own), (1.0, shaded)])
}

/// Light that falls off round a middle, `radius` far: a sprite to be placed
/// `as_light()`.
fn glow(radius: f64, scale: f64, color: Color, strength: f32) -> Sprite {
    let middle = Point::new(radius, radius);
    Sprite::draw(Size::new(radius * 2.0, radius * 2.0), scale, |painter| {
        let stops = [
            (0.0, color.with_alpha(strength)),
            (0.5, color.with_alpha(strength * 0.35)),
            (1.0, color.with_alpha(0.0)),
        ];
        painter.fill(&Circle::new(middle, radius), Gradient::radial(middle, radius, stops));
    })
}

/// The kept pictures of a field.
pub(crate) struct Kit {
    /// Squares of each of the two greens.
    pub(super) ground: [Vec<Sprite>; 2],
    pub(super) tufts: Vec<Sprite>,
    /// A flower of each color.
    pub(super) flowers: Vec<Sprite>,
    pub(super) berry: Sprite,
    pub(super) berry_light: Sprite,
    pub(super) golden: Sprite,
    pub(super) golden_light: Sprite,
    pub(super) lamp: Sprite,
    /// What a lamp lights round it, and its flame.
    pub(super) lamp_light: Sprite,
    pub(super) flame_light: Sprite,
}

impl Kit {
    pub(crate) fn new(field: &Field, palette: &Palette) -> Kit {
        let mut dice = Dice::new(5);
        let square = |green: Color, dice: &mut Dice| ground(field, palette, green, dice);
        let ground =
            palette.ground.map(|green| (0..SQUARES).map(|_| square(green, &mut dice)).collect());
        let tufts = (0..TUFTS).map(|_| tuft(field, palette, &mut dice)).collect();
        let flowers = palette.petals.iter().map(|&petal| flower(field, palette, petal)).collect();
        let (cell, scale, drawn) = (field.cell, field.scale, field.drawn());
        let lit = |size: f64, color: Color| glow(size * 1.9 * cell, scale, color, 0.42);
        Kit {
            ground,
            tufts,
            flowers,
            berry: berry(field, palette, palette.berry),
            berry_light: lit(0.92, palette.berry[1]),
            golden: berry(field, palette, palette.golden),
            golden_light: lit(0.95, palette.golden[1]),
            lamp: lamp(field, palette),
            lamp_light: glow(95.0 * 0.9 * drawn, scale, palette.lamp, 0.32),
            flame_light: glow(18.0 * 0.9 * drawn, scale, palette.flame[0], 0.95),
        }
    }

    /// Draws a berry at `at`, `size` of its own size, with the light it
    /// gives.
    pub(crate) fn berry(&self, painter: &mut Painter<'_>, at: Point, golden: bool, size: f64) {
        let (light, berry) = if golden {
            (&self.golden_light, &self.golden)
        } else {
            (&self.berry_light, &self.berry)
        };
        painter.sprite(light, Pose::at(at).faded(size.min(1.0) as f32).as_light());
        painter.sprite(berry, Pose::at(at).sized(size));
    }

    /// Draws the flower that opened in a cell with `middle`, the `number`th
    /// of the garden, `open` of the way.
    pub(crate) fn flower(
        &self,
        painter: &mut Painter<'_>,
        middle: Point,
        number: usize,
        open: f64,
        drawn: f64,
    ) {
        let turn = |x: f64| x * 1.7 + (1.0 - open) * 0.6;
        let kinds = self.flowers.len();
        let (large, small) = (number % kinds, (number + 1) % kinds);
        let at = middle + Vector::new(-3.0 * drawn, 2.0 * drawn);
        let beside = middle + Vector::new(6.0 * drawn, -5.0 * drawn);
        let seed = number as f64;
        painter
            .sprite(&self.flowers[large], Pose::at(at).turned(turn(seed)).sized(open).faded(0.88));
        painter.sprite(
            &self.flowers[small],
            Pose::at(beside).turned(turn(seed + 2.0)).sized(open * 0.62).faded(0.8),
        );
    }

    /// Draws a lamp whose light lies on what is there already.
    pub(crate) fn lamp(&self, painter: &mut Painter<'_>, at: Point) {
        painter.sprite(&self.lamp_light, Pose::at(at).as_light());
        painter.sprite(&self.lamp, Pose::at(at));
        painter.sprite(&self.flame_light, Pose::at(at).as_light());
    }
}

/// A square of ground with, more often than not, a few blades of grass.
fn ground(field: &Field, palette: &Palette, green: Color, dice: &mut Dice) -> Sprite {
    let (cell, drawn) = (field.cell, field.drawn());
    let green = Color::mix(green, palette.blade, (dice.part() * 0.07) as f32);
    let grass = (dice.part() < 0.55)
        .then(|| Point::new((0.2 + dice.part() * 0.6) * cell, (0.3 + dice.part() * 0.5) * cell));
    Sprite::draw(Size::new(cell, cell), field.scale, |painter| {
        let square = Rect::new(Point::new(0.0, 0.0), Size::new(cell, cell)).inset(0.5 * drawn);
        painter.fill(&RoundedRect::new(square, 4.0 * drawn), green);
        let Some(at) = grass else { return };
        let mut blades = Path::new();
        for (from, x, y) in [(0.0, -2.0, -4.0), (1.0, 1.5, -5.0), (2.0, 4.5, -3.5)] {
            blades.move_to(at + Vector::new(from * drawn, 0.0));
            blades.line_to(at + Vector::new(x * drawn, y * drawn));
        }
        painter.stroke(&blades, palette.blade.with_alpha(0.5), &StrokeStyle::new(0.9 * drawn));
    })
}

/// The leaves of one cell of a hedge, which reach a little out of it.
fn tuft(field: &Field, palette: &Palette, dice: &mut Dice) -> Sprite {
    let drawn = field.drawn();
    let reach = REACH * drawn;
    let side = field.cell + 2.0 * reach;
    Sprite::draw(Size::new(side, side), field.scale, |painter| {
        for _ in 0..LEAVES {
            let at = Point::new(reach + dice.part() * field.cell, reach + dice.part() * field.cell);
            let long = (2.6 + dice.part() * 2.8) * drawn;
            let angle = dice.part() * TAU;
            let green = palette.hedge[dice.below(4)];
            painter.fill(&ellipse(at, Vector::new(long, long * 0.55), angle), green);
            let mut vein = Path::new();
            let along = Vector::new(long * angle.cos(), long * angle.sin());
            vein.move_to(at + Vector::new(-along.x, -along.y));
            vein.line_to(at + along);
            painter.stroke(&vein, white(0.10), &StrokeStyle::new(0.6 * drawn));
        }
    })
}

fn flower(field: &Field, palette: &Palette, petal: Color) -> Sprite {
    let size = field.cell * 0.42;
    let side = size * 2.2;
    let middle = Point::new(side / 2.0, side / 2.0);
    Sprite::draw(Size::new(side, side), field.scale, |painter| {
        for number in 0..5 {
            let turn = Transform::rotate(f64::from(number) * TAU / 5.0)
                .then(&Transform::translate(Vector::new(middle.x, middle.y)));
            painter.transform(turn, |painter| {
                let at = Point::new(0.0, -size * 0.52);
                painter.fill(&ellipse(at, Vector::new(size * 0.30, size * 0.44), 0.0), petal);
            });
        }
        painter.fill(&Circle::new(middle, size * 0.22), palette.heart);
    })
}

/// A berry of small round fruits, with its leaves on top.
fn berry(field: &Field, palette: &Palette, colors: [Color; 3]) -> Sprite {
    let size = field.cell * 0.93;
    let side = size * 1.5;
    let middle = Point::new(side / 2.0, side / 2.0);
    let place = |x: f64, y: f64| middle + Vector::new(x * size, y * size);
    let fruits = [
        (0.0, -0.22),
        (-0.24, -0.12),
        (0.24, -0.12),
        (-0.14, 0.12),
        (0.14, 0.12),
        (-0.32, 0.1),
        (0.32, 0.1),
        (0.0, 0.32),
    ];
    Sprite::draw(Size::new(side, side), field.scale, |painter| {
        painter.fill(&Circle::new(place(0.0, 0.04), size * 0.47), colors[2]);
        for (x, y) in fruits {
            let lit = round(place(x - 0.05, y - 0.02), size * 0.22, colors);
            painter.fill(&Circle::new(place(x, y + 0.04), size * 0.175), lit);
            painter.fill(&Circle::new(place(x - 0.06, y - 0.03), size * 0.04), white(0.55));
        }
        for angle in [-0.7_f64, 0.1, 0.85] {
            let stem = place(0.0, -0.38);
            let out = Vector::new(angle.sin() * size * 0.10, -angle.cos() * size * 0.10);
            let leaf = ellipse(stem + out, Vector::new(size * 0.085, size * 0.2), angle);
            painter.fill(&leaf, palette.stalk);
        }
    })
}

/// A lamp's box with its flame, without the light it gives.
fn lamp(field: &Field, palette: &Palette) -> Sprite {
    let size = 0.9 * field.drawn();
    let side = 24.0 * size;
    let middle = Point::new(side / 2.0, side / 2.0);
    let rect = |x: f64, y: f64, width: f64, height: f64| {
        let corner = middle + Vector::new(x * size, y * size);
        Rect::new(corner, Size::new(width * size, height * size))
    };
    Sprite::draw(Size::new(side, side), field.scale, |painter| {
        let glass = RoundedRect::new(rect(-6.0, -7.0, 12.0, 14.0), 3.0 * size);
        let lit = Gradient::linear(
            middle + Vector::new(0.0, -7.0 * size),
            middle + Vector::new(0.0, 7.0 * size),
            [(0.0, palette.flame[0]), (1.0, palette.flame[1])],
        );
        painter.fill(&glass, lit);
        painter.stroke(&glass, palette.wood[3], &StrokeStyle::new(1.6 * size));
        let lid = RoundedRect::new(rect(-7.5, -9.5, 15.0, 3.5), 1.5 * size);
        painter.fill(&lid, palette.wood[3]);
    })
}
