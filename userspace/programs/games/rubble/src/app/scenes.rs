// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures on the pages: the scene behind them, a level's wall, a
//! wall of the person's own, single bricks and capsules, and what How to
//! play tells.

use std::sync::Arc;

use dukui::layout::{Rect, Size, Vector};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::{Canvas, CanvasCx};

use crate::draw::{self, Look, picture};
use crate::levels;
use crate::rules::Power;
use crate::rules::field::BRICK_WIDTH;
use crate::walls::{self, Material, Place, Wall};

/// A brick of the hero's wall, and where the wall stands on the home page:
/// how many of its columns show, and how far it is from the page's top.
const HERO: Size = Size::new(44.0, 21.0);
const HERO_COLUMNS: f64 = 12.0;
const HERO_TOP: f64 = 22.0;
const HERO_WALL: &str = "rubble 1\nname: Gate\nplace: Quarry\n\n\
    ..tttttttttttt..\n\
    ..tcccccccccct..\n\
    ..tcs......sct..\n\
    ..ii........ii..\n";
/// The narrowest page with a wall beside its title.
const HERO_FROM: f64 = 860.0;
/// The rubble on a page's ground, and the pixels of its unit.
const RUBBLE: usize = 150;
const RUBBLE_UNIT: f64 = 1.0;

/// The quarry behind the home page as large as the window: an arch that
/// hangs from its top beside the title, a ball under it, and rubble on the
/// ground.
pub(super) fn behind<C>() -> Canvas<C> {
    canvas(|painter, cx: &CanvasCx<'_, '_>| {
        let (look, size) = (Look::of(cx.scheme(), |token| cx.color(token)), cx.size());
        draw::scene(painter, look, size, Place::Quarry);
        if matches!(look, Look::Contrast(_)) {
            return;
        }
        if size.width >= HERO_FROM {
            hero(painter, look, size, cx.right_to_left());
        }
        let materials = [Material::Clay, Material::Sandstone, Material::Stone];
        let pieces = draw::strewn(RUBBLE, size.width / RUBBLE_UNIT, &materials);
        draw::rubble(painter, look, size, RUBBLE_UNIT, &pieces);
    })
    .redraw_when(&"behind")
}

/// The arch where the title's line ends, and its ball.
fn hero(painter: &mut Painter<'_>, look: Look, size: Size, from_the_right: bool) {
    let Ok(wall) = walls::read(HERO_WALL.as_bytes()) else { return };
    let left = if from_the_right { 0.0 } else { size.width - HERO_COLUMNS * HERO.width };
    let corner = Point::new(left, HERO_TOP);
    // The wall's outer columns go beyond the picture's own ones.
    let start = corner - Vector::new(2.0 * HERO.width, 0.0);
    let place = Rect::new(corner, Size::new(HERO_COLUMNS * HERO.width, 5.0 * HERO.height));
    painter.clip(&place, |painter| draw::bricks_of(painter, look, &wall, start, HERO));
    let ball = corner + Vector::new(HERO_COLUMNS / 2.0 * HERO.width, 3.0 * HERO.height);
    draw::ball(painter, look, ball, HERO.width / f64::from(BRICK_WIDTH));
}

/// The place alone, as large as the window.
pub(super) fn place<C>(place: Place) -> Canvas<C> {
    picture(&place, move |painter, look, size| draw::scene(painter, look, size, place))
}

/// A wall in its place, as wide as the element.
pub(super) fn wall<C>(wall: &Arc<Wall>) -> Canvas<C> {
    let drawn = Arc::clone(wall);
    picture(wall, move |painter, look, size| draw::wall(painter, look, size, &drawn))
}

/// The wall of a level.
pub(super) fn level<C>(number: u8) -> Canvas<C> {
    picture(&number, move |painter, look, size| {
        if let Some(wall) = levels::level(number) {
            draw::wall(painter, look, size, &wall);
        }
    })
}

/// A brick of `material`, as large as the element.
pub(super) fn brick<C>(material: Material) -> Canvas<C> {
    picture(&material, move |painter, look, size| draw::sample(painter, look, size, material))
}

/// A capsule with `power` in it, for the strip.
pub(super) fn capsule<C>(power: Power) -> Element<C> {
    picture(&power, move |painter, look, size| {
        let unit = size.height / 24.0;
        let middle = Point::new(size.width / 2.0, size.height / 2.0);
        draw::capsule(painter, look, power, middle, unit);
    })
    .width(Length::Fixed(30.0))
    .height(Length::Fixed(18.0))
}

/// `balls` balls for the `lives` there are.
pub(super) fn lives<C>(balls: u8, lives: u8) -> Element<C> {
    const EACH: f64 = 17.0;
    picture(&balls, move |painter, look, size| {
        for ball in 0..balls {
            let middle = Point::new((f64::from(ball) + 0.5) * EACH, size.height / 2.0);
            draw::ball(painter, look, middle, 0.8);
        }
    })
    .describe(t!("lives", lives = lives))
    .width(Length::Fixed(f64::from(balls) * EACH))
    .height(Length::Fixed(EACH))
}

/// What How to play tells, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lesson {
    Steer,
    Fall,
    Bricks,
    Capsules,
    Build,
}

impl Lesson {
    pub(super) const ALL: [Lesson; 5] =
        [Lesson::Steer, Lesson::Fall, Lesson::Bricks, Lesson::Capsules, Lesson::Build];
}

/// The picture of a lesson.
pub(super) fn lesson<C>(lesson: Lesson) -> Canvas<C> {
    picture(&lesson, move |painter, look, size| {
        draw::scene(painter, look, size, Place::Quarry);
        let unit = size.width / 260.0;
        let at = |x: f64, y: f64| Point::new(x * size.width, y * size.height);
        match lesson {
            Lesson::Steer => {
                draw::paddle(painter, look, at(0.5, 0.82), 96.0, unit);
                draw::ball(painter, look, at(0.68, 0.4), unit * 1.3);
            }
            Lesson::Fall => falling(painter, look, size),
            Lesson::Bricks => in_rows(painter, look, size, &Material::ALL),
            Lesson::Capsules => {
                draw::capsule(painter, look, Power::Wide, at(0.3, 0.34), unit * 1.3);
                draw::capsule(painter, look, Power::Triple, at(0.68, 0.62), unit * 1.3);
            }
            Lesson::Build => {
                in_rows(painter, look, size, &[Material::Clay, Material::Glass, Material::Clay]);
            }
        }
    })
}

/// A brick that hangs, and one that came loose under a gap.
fn falling(painter: &mut Painter<'_>, look: Look, size: Size) {
    let brick = Size::new(size.width / 4.0, size.width / 4.0 * 0.48);
    let mut at = |x: f64, y: f64, material| {
        let place = Rect::new(Point::new(x * brick.width, y), brick);
        draw::one(painter, look, place, material);
    };
    at(0.0, 0.0, Material::Stone);
    at(1.0, 0.0, Material::Stone);
    at(3.0, 0.0, Material::Stone);
    at(2.0, size.height * 0.5, Material::Clay);
    at(3.0, size.height * 0.56, Material::Clay);
}

/// Bricks of `materials` side by side, three in a row.
fn in_rows(painter: &mut Painter<'_>, look: Look, size: Size, materials: &[Material]) {
    let brick = Size::new(size.width / 4.0, size.width / 4.0 * 0.48);
    let rows = materials.len().div_ceil(3) as f64;
    let top = (size.height - rows * brick.height) / 2.0;
    for (at, &material) in materials.iter().enumerate() {
        let (column, row) = ((at % 3) as f64 + 0.5, (at / 3) as f64);
        let corner = Point::new(column * brick.width, top + row * brick.height);
        draw::one(painter, look, Rect::new(corner, brick), material);
    }
}
