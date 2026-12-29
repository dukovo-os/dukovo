// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four places a wall stands in: the steps of a quarry at dusk, the lit
//! windows of an old town, arches before the fire of a glassworks, and the
//! hills under a summit at night.
//!
//! A place fills the whole view, however wide, and is darker than any brick,
//! so that a ball is seen in front of it everywhere.

use std::f64::consts::PI;

use dukui::layout::{Circle, Path, Point, Rect, Size, Vector};
use dukui::render::{BlendMode, Painter, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::kit::{Dice, WHITE, polygon};
use super::look::Palette;
use crate::walls::Place;

/// The height the places were drawn for. What has a size of its own grows
/// and shrinks with the view's.
const DRAWN_FOR: f64 = 540.0;
/// Where the colors of a sky stand between its top and the ground, and how
/// much of the veil lies over the top, the middle and the ground.
const STOPS: [f64; 4] = [0.0, 0.45, 0.8, 1.0];
const VEIL: [f32; 3] = [0.42, 0.30, 0.58];

/// The colors of the sky of `place` as they show under the veil.
#[cfg(test)]
pub(super) fn veiled(palette: &Palette, place: Place) -> [Color; 4] {
    let [top, upper, lower, ground] = palette.sky(place);
    let veil = palette.places.veil;
    [(top, VEIL[0]), (upper, 0.31), (lower, 0.47), (ground, VEIL[2])]
        .map(|(color, veiled)| Color::mix(color, veil, veiled))
}

/// Draws `place` over a view of `size`.
pub(crate) fn place(painter: &mut Painter<'_>, palette: &Palette, size: Size, place: Place) {
    let scene = Scene { palette, size, sky: palette.sky(place), drawn: size.height / DRAWN_FOR };
    let mut dice = Dice::new(place as u64 + 3);
    scene.sky(painter, &mut dice);
    match place {
        Place::Quarry => scene.quarry(painter, &mut dice),
        Place::OldTown => scene.town(painter, &mut dice),
        Place::Glassworks => scene.arches(painter),
        Place::Summit => scene.hills(painter, &mut dice),
    }
    let veil = palette.places.veil;
    let stops = [(0.0, VEIL[0]), (0.5, VEIL[1]), (1.0, VEIL[2])];
    let stops = stops.map(|(at, alpha)| (at, veil.with_alpha(alpha)));
    painter.fill(&scene.whole(), scene.down(0.0, 1.0, stops));
}

/// A line of hills or steps: how high it stands, how much it goes up and
/// down, and how long a step of it is.
struct Ridge {
    base: f64,
    height: f64,
    step: f64,
    color: Color,
    /// Whether it goes up and down in steps, as rock that was cut does.
    is_cut: bool,
}

struct Scene<'a> {
    palette: &'a Palette,
    size: Size,
    sky: [Color; 4],
    /// The pixels of one that was drawn.
    drawn: f64,
}

impl Scene<'_> {
    fn whole(&self) -> Rect {
        Rect::new(Point::new(0.0, 0.0), self.size)
    }

    fn at(&self, x: f64, y: f64) -> Point {
        Point::new(self.size.width * x, self.size.height * y)
    }

    /// A gradient straight down, between two parts of the height.
    fn down(&self, from: f64, to: f64, stops: impl AsRef<[(f64, Color)]>) -> Gradient {
        Gradient::linear(self.at(0.0, from), self.at(0.0, to), stops)
    }

    fn sky(&self, painter: &mut Painter<'_>, dice: &mut Dice) {
        let stops: Vec<(f64, Color)> = STOPS.into_iter().zip(self.sky).collect();
        painter.fill(&self.whole(), self.down(0.0, 1.0, stops));
        for _ in 0..60 {
            let at = self.at(dice.part(), dice.part() * 0.5);
            let star = Circle::new(at, (0.4 + dice.part() * 0.9) * self.drawn);
            painter.fill(&star, WHITE.with_alpha(0.12 + dice.part() as f32 * 0.35));
        }
        let (sun, reach) = (self.at(0.72, 0.86), self.size.height * 0.55);
        let light = [(0.0, 0.42), (0.5, 0.15), (1.0, 0.0)];
        let light = light.map(|(at, alpha)| (at, self.sky[3].with_alpha(alpha)));
        painter.blend(BlendMode::Screen, |painter| {
            painter.fill(&Circle::new(sun, reach), Gradient::radial(sun, reach, light));
        });
    }

    fn mixed(&self, one: usize, other: usize, part: f32) -> Color {
        Color::mix(self.sky[one], self.sky[other], part)
    }

    fn ridge(&self, painter: &mut Painter<'_>, dice: &mut Dice, ridge: &Ridge) {
        let Size { width, height } = self.size;
        let mut height_at =
            |swing: f64| (ridge.base + (dice.part() - 0.5) * ridge.height * swing) * height;
        let mut at = Point::new(0.0, height_at(1.0));
        let mut path = Path::new();
        path.move_to(Point::new(0.0, height));
        path.line_to(at);
        let mut number = 0;
        while at.x < width {
            // Steps of different lengths, none of them a chance of its own.
            let long = ridge.step * self.drawn * (0.7 + 0.2 * f64::from(number % 4));
            let next = Point::new(at.x + long, height_at(2.0));
            if ridge.is_cut {
                path.line_to(Point::new(next.x, at.y));
                path.line_to(next);
            } else {
                let lift = ridge.height * height * 0.4;
                let middle = Point::new((at.x + next.x) / 2.0, (at.y + next.y) / 2.0 - lift);
                path.quad_to(middle, next);
            }
            (at, number) = (next, number + 1);
        }
        path.line_to(Point::new(at.x, height));
        path.close();
        painter.fill(&path, ridge.color);
    }

    fn quarry(&self, painter: &mut Painter<'_>, dice: &mut Dice) {
        let steps = [
            (0.66, 0.05, 60.0, self.mixed(1, 2, 0.35)),
            (0.74, 0.06, 80.0, self.mixed(0, 1, 0.75)),
            (0.84, 0.05, 70.0, self.mixed(0, 1, 0.35)),
        ];
        for (base, height, step, color) in steps {
            self.ridge(painter, dice, &Ridge { base, height, step, color, is_cut: true });
        }
    }

    /// Houses with gables, some of whose windows are lit.
    fn town(&self, painter: &mut Painter<'_>, dice: &mut Dice) {
        let drawn = self.drawn;
        // As close together in a wide view as in the drawing's.
        let houses = (26.0 * self.size.width / drawn / 924.0).ceil() as usize;
        for number in 0..houses.min(120) {
            let wide = (20.0 + dice.part() * 34.0) * drawn;
            let left = (number as f64 + dice.part()) / houses as f64 * self.size.width - 20.0;
            let top = self.size.height * (0.62 + dice.part() * 0.2);
            let color = self.mixed(0, 1, 0.3 + dice.part() as f32 * 0.4);
            let corner = Point::new(left, top);
            let walls = Rect::new(corner, Size::new(wide, self.size.height - top));
            painter.fill(&walls, color);
            let gable = (16.0 + dice.part() * 12.0) * drawn;
            let roof = [(-3.0 * drawn, 0.0), (wide / 2.0, -gable), (wide + 3.0 * drawn, 0.0)];
            painter.fill(&polygon(&roof.map(|(x, y)| corner + Vector::new(x, y))), color);
            for floor in 0..3 {
                let along = 5.0 * drawn + dice.part() * (wide - 12.0 * drawn);
                if dice.part() < 0.6 {
                    let up = (8.0 + 14.0 * f64::from(floor)) * drawn;
                    let window = corner + Vector::new(along, up);
                    let window = Rect::new(window, Size::new(4.0 * drawn, 6.0 * drawn));
                    painter.fill(&window, self.palette.places.window.with_alpha(0.75));
                }
            }
        }
    }

    /// Arches with a fire behind them.
    fn arches(&self, painter: &mut Painter<'_>) {
        let count = (6.0 * self.size.width / self.drawn / 924.0).round().clamp(2.0, 24.0);
        let wide = self.size.width / count * 0.75;
        let (top, ground) = (self.size.height * 0.62, self.size.height);
        let [near, far] = self.palette.places.fire;
        for number in 0..count as usize {
            let middle = self.size.width * (number as f64 + 0.5) / count;
            let mut arch = Path::new();
            arch.move_to(Point::new(middle - wide / 2.0, ground));
            arch.line_to(Point::new(middle - wide / 2.0, top));
            let radii = Vector::new(wide / 2.0, wide / 2.0);
            arch.arc_to(radii, PI, false, true, Point::new(middle + wide / 2.0, top));
            arch.line_to(Point::new(middle + wide / 2.0, ground));
            let light = [(0.0, near.with_alpha(0.24)), (1.0, far.with_alpha(0.05))];
            painter.fill(&arch, self.down(0.5, 1.0, light));
            painter.stroke(&arch, self.sky[0].with_alpha(0.8), &StrokeStyle::new(5.0 * self.drawn));
        }
    }

    /// Hills, and the dome of a house that looks at the stars.
    fn hills(&self, painter: &mut Painter<'_>, dice: &mut Dice) {
        let far = Ridge {
            base: 0.72,
            height: 0.09,
            step: 110.0,
            color: self.mixed(1, 2, 0.4),
            is_cut: false,
        };
        let near = Ridge {
            base: 0.82,
            height: 0.08,
            step: 130.0,
            color: self.mixed(0, 1, 0.6),
            is_cut: false,
        };
        self.ridge(painter, dice, &far);
        self.ridge(painter, dice, &near);
        let (at, radius) = (self.at(0.2, 0.80), 46.0 * self.drawn);
        let color = self.mixed(0, 1, 0.15);
        painter.fill(&Circle::new(at, radius), color);
        let walls = at + Vector::new(-radius, 0.0);
        painter.fill(&Rect::new(walls, Size::new(radius * 2.0, self.size.height)), color);
    }
}
