// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures a frame is put together from, each drawn once for a size of
//! the field and a look, and kept: bricks, the ball, capsules, and what bursts
//! and glows.

use std::f64::consts::TAU;

use dukui::Random;
use dukui::layout::{Circle, Path, Point, Rect, Size, Vector};
use dukui::render::{Painter, Sprite, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::field::Field;
use super::heap::Piece;
use super::look::{Look, Palette};
use super::{bricks, things};
use crate::rules::field::{BALL, BRICK_WIDTH, CAPSULE_HEIGHT, CAPSULE_WIDTH, PADDLE_HEIGHT};
use crate::rules::{Brick, Power};
use crate::walls::{Cell, Material};

/// How many bricks of a material differ in their specks, how many shapes the
/// pieces on the ground have, and how many the shards that fly.
const GRAINS: usize = 4;
const PIECES: usize = 8;
const SHARDS: usize = 4;
/// How far the kept light reaches, in the field's lengths. A lamp of another
/// size is this one, larger or smaller.
pub(super) const LIGHT: f64 = 32.0;
/// How large the kept cloud of dust is, and how long the dust behind a
/// falling brick.
pub(super) const CLOUD: f64 = 54.0;
pub(super) const STREAK: f64 = 50.0;

pub(super) const WHITE: Color = Color::rgb8(255, 255, 255);
pub(super) const BLACK: Color = Color::rgb8(0, 0, 0);
/// What rubble on the ground is darkened with.
const NIGHT: Color = Color::rgb8(0x0A, 0x10, 0x20);

const POWERS: [Power; 5] = [Power::Wide, Power::Easy, Power::Triple, Power::Catch, Power::Life];

/// Numbers from 0 to 1 for how something looks, which never touch a game.
pub(crate) struct Dice(Random);

impl Dice {
    pub(crate) fn new(seed: u64) -> Dice {
        Dice(Random::from_seed(seed))
    }

    pub(crate) fn part(&mut self) -> f64 {
        f64::from(self.0.below(1 << 16)) / f64::from(1 << 16)
    }

    pub(crate) fn below(&mut self, count: usize) -> usize {
        self.0.below(count as u32) as usize
    }
}

/// The shape with these corners.
pub(super) fn polygon(corners: &[Point]) -> Path {
    let mut path = Path::new();
    for (number, &corner) in corners.iter().enumerate() {
        if number == 0 { path.move_to(corner) } else { path.line_to(corner) }
    }
    path.close();
    path
}

/// The kept pictures of a field.
pub(super) struct Kit {
    /// Those of each material, whole and then cracked, in all their grains.
    bricks: Vec<Sprite>,
    pub(super) ball: Sprite,
    capsules: [Sprite; POWERS.len()],
    /// What is there beside the shapes that the game needs; none in high
    /// contrast.
    pub(super) shine: Option<Shine>,
}

/// What glows, bursts and lies about.
pub(super) struct Shine {
    pieces: Vec<Sprite>,
    shards: Vec<Sprite>,
    /// A disc of a trail, as large as the ball.
    pub(super) dot: Sprite,
    /// White light, to be tinted.
    pub(super) light: Sprite,
    /// Dust, [`CLOUD`] large.
    pub(super) cloud: Sprite,
    pub(super) streak: Sprite,
}

impl Kit {
    pub(super) fn new(field: &Field, look: Look) -> Kit {
        let (unit, scale) = (field.unit(), field.scale);
        let kinds = Material::ALL
            .into_iter()
            .flat_map(|material| [false, true].map(|cracked| Brick { material, cracked }));
        let size = field.brick();
        let drawn = |brick: Brick, grain: usize| {
            let place = Rect::new(Point::default(), size);
            Sprite::draw(size, scale, |painter| {
                bricks::brick(painter, look, place, unit, brick, grain as u64 + 11);
            })
        };
        let round = |width: f64, height: f64, draw: &dyn Fn(&mut Painter<'_>, Point)| {
            let size = Size::new(width * unit, height * unit);
            let middle = Point::new(size.width / 2.0, size.height / 2.0);
            Sprite::draw(size, scale, |painter| draw(painter, middle))
        };
        let across = f64::from(BALL) * 2.0 + 4.0;
        let (width, height) = (f64::from(CAPSULE_WIDTH) + 4.0, f64::from(CAPSULE_HEIGHT) + 4.0);
        Kit {
            bricks: kinds
                .flat_map(|brick| (0..GRAINS).map(move |grain| (brick, grain)))
                .map(|(brick, grain)| drawn(brick, grain))
                .collect(),
            ball: round(across, across, &|painter, at| things::ball(painter, look, at, unit)),
            capsules: POWERS.map(|power| {
                round(width, height, &|painter, at| {
                    things::capsule(painter, look, power, at, unit);
                })
            }),
            shine: match look {
                Look::Colors(palette) => Some(Shine::new(palette, unit, scale)),
                Look::Contrast(_) => None,
            },
        }
    }

    pub(super) fn brick(&self, brick: Brick, cell: Cell) -> &Sprite {
        let kind = brick.material as usize * 2 + usize::from(brick.cracked);
        let grain = (usize::from(cell.column) * 7 + usize::from(cell.row) * 5) % GRAINS;
        &self.bricks[kind * GRAINS + grain]
    }

    pub(super) fn capsule(&self, power: Power) -> &Sprite {
        &self.capsules[power as usize]
    }
}

/// The paddle, `width` of the field's lengths wide.
pub(super) fn paddle(field: &Field, look: Look, width: f64) -> Sprite {
    let unit = field.unit();
    let size = Size::new((width + 4.0) * unit, (f64::from(PADDLE_HEIGHT) + 4.0) * unit);
    let middle = Point::new(size.width / 2.0, size.height / 2.0);
    Sprite::draw(size, field.scale, |painter| {
        things::paddle(painter, look, middle, width, unit);
    })
}

impl Shine {
    fn new(palette: &Palette, unit: f64, scale: f64) -> Shine {
        let mut dice = Dice::new(21);
        let of_each = |count: usize| {
            Material::ALL
                .into_iter()
                .flat_map(move |material| (0..count).map(move |at| (material, at)))
        };
        let square = |half: f64, draw: &dyn Fn(&mut Painter<'_>, Point)| {
            let size = Size::new(half * 2.0 * unit, half * 2.0 * unit);
            let middle = Point::new(half * unit, half * unit);
            Sprite::draw(size, scale, |painter| draw(painter, middle))
        };
        let round = |half: f64, color: Color, stops: [(f64, f32); 3]| {
            square(half, &|painter, middle| {
                let reach = half * unit;
                let stops = stops.map(|(at, alpha)| (at, color.with_alpha(alpha)));
                let light = Gradient::radial(middle, reach, stops);
                painter.fill(&Circle::new(middle, reach), light);
            })
        };
        let streak = Size::new((f64::from(BRICK_WIDTH) - 6.0) * unit, STREAK * unit);
        let dust = palette.things.dust;
        Shine {
            pieces: of_each(PIECES)
                .map(|(material, shape)| {
                    square(11.0, &|painter, at| piece(painter, palette, material, shape, at, unit))
                })
                .collect(),
            shards: of_each(SHARDS)
                .map(|(material, at)| shard(palette, material, at, unit, scale, &mut dice))
                .collect(),
            dot: square(f64::from(BALL), &|painter, middle| {
                painter.fill(&Circle::new(middle, f64::from(BALL) * unit), palette.things.trail);
            }),
            light: round(LIGHT, WHITE, [(0.0, 1.0), (0.5, 0.35), (1.0, 0.0)]),
            cloud: cloud(dust, unit, scale),
            streak: Sprite::draw(streak, scale, |painter| {
                let stops = [(0.0, dust.with_alpha(0.0)), (1.0, dust.with_alpha(0.2))];
                let end = Point::new(0.0, streak.height);
                let whole = Rect::new(Point::default(), streak);
                painter.fill(&whole, Gradient::linear(Point::default(), end, stops));
            }),
        }
    }

    pub(super) fn piece(&self, piece: &Piece) -> &Sprite {
        &self.pieces[piece.material as usize * PIECES + piece.shape % PIECES]
    }

    pub(super) fn shard(&self, material: Material, shape: usize) -> &Sprite {
        &self.shards[material as usize * SHARDS + shape % SHARDS]
    }
}

/// Five puffs of `dust` beside one another, each second one a little lower.
fn cloud(dust: Color, unit: f64, scale: f64) -> Sprite {
    let (reach, apart, lower) = (CLOUD * 0.6 * unit, CLOUD * 0.4 * unit, 3.0 * unit);
    let size = Size::new((apart * 2.0 + reach) * 2.0, (lower + reach) * 2.0);
    let middle = Point::new(size.width / 2.0, size.height / 2.0);
    Sprite::draw(size, scale, |painter| {
        for puff in 0..5 {
            let down = if puff % 2 == 0 { -lower } else { lower };
            let at = middle + Vector::new((f64::from(puff) - 2.0) * apart, down);
            let stops = [(0.0, dust.with_alpha(0.22)), (1.0, dust.with_alpha(0.0))];
            painter.fill(&Circle::new(at, reach), Gradient::radial(at, reach, stops));
        }
    })
}

/// Draws a piece of rubble round `at`: five corners, of a size and a shade
/// that go with its `shape`.
pub(super) fn piece(
    painter: &mut Painter<'_>,
    palette: &Palette,
    material: Material,
    shape: usize,
    at: Point,
    unit: f64,
) {
    let mut dice = Dice::new(shape as u64 + 40);
    let [_, own, shaded] = palette.brick(material);
    let size = (3.0 + 6.0 * (shape % PIECES) as f64 / PIECES as f64) * unit;
    let corners: Vec<Point> = (0..5)
        .map(|corner| {
            let angle = f64::from(corner) * TAU / 5.0;
            let (x, y) = (0.7 + dice.part() * 0.5, 0.6 + dice.part() * 0.4);
            at + Vector::new(angle.cos() * size * x, angle.sin() * size * y)
        })
        .collect();
    let dark = 0.35 + 0.4 * dice.part() as f32;
    let color = Color::mix(Color::mix(own, shaded, dark), NIGHT, 0.25);
    let shape = polygon(&corners);
    painter.fill(&shape, color);
    let edge = Color::mix(shaded, BLACK, 0.4).with_alpha(0.9);
    painter.stroke(&shape, edge, &StrokeStyle::new(0.8 * unit));
}

/// A splinter that flies off a brick.
fn shard(
    palette: &Palette,
    material: Material,
    number: usize,
    unit: f64,
    scale: f64,
    dice: &mut Dice,
) -> Sprite {
    let [lit, own, shaded] = palette.brick(material);
    let long = (2.4 + 4.0 * dice.part()) * unit;
    let side = long * 2.4;
    let middle = Point::new(side / 2.0, side / 2.0);
    Sprite::draw(Size::new(side, side), scale, |painter| {
        let corners = [(-1.0, 0.0), (0.0, -0.9), (0.9, 0.3), (0.1, 1.0)];
        let corners = corners.map(|(x, y)| middle + Vector::new(x * long, y * long));
        let shape = polygon(&corners);
        painter.fill(&shape, if number.is_multiple_of(2) { lit } else { own });
        painter.stroke(&shape, shaded.with_alpha(0.9), &StrokeStyle::new(0.8 * unit));
    })
}
