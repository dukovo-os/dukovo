// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scenes made by chance, at the scales displays have, drawn in the quick
//! ways and in the slow one: a frame of what changed since the last one, in
//! many small parts at once, has the pixels that the same scene drawn whole
//! has.

use vello_common::fearless_simd::Level;

use crate::color::Color;
use crate::damage::Spots;
use crate::geometry::{Circle, Path, Point, Rect, RoundedRect, Size, Transform, Vector};
use crate::painter::Painter;
use crate::scene::{BlendMode, Scene};
use crate::sprite::{Pose, Sprite};
use crate::stroke::StrokeStyle;
use crate::tiles::{CallingThread, Content, Piece, PixelRect, Pixels, Renderer};

/// More than a tile each way, and no whole number of blocks.
const SIDES: (u16, u16) = (301, 273);

/// Numbers that are the same in every run.
pub(in crate::tiles) struct Dice(pub(in crate::tiles) u64);

impl Dice {
    pub(in crate::tiles) fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    /// From `from` up to `to`, in parts of 1024.
    pub(in crate::tiles) fn between(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.below(1024) as f64 / 1024.0
    }

    pub(in crate::tiles) fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u64) as usize]
    }
}

/// What moves from one frame to the next, and how it is shown.
#[derive(Clone, Copy)]
struct Thing {
    kind: u64,
    at: Point,
    turn: f64,
    size: f64,
    color: Color,
}

impl Thing {
    fn of(dice: &mut Dice) -> Thing {
        let colors = ["#ff8040", "#3060ff", "#f0f0e0c0", "#20c06080"];
        let coarse = dice.below(3) == 0;
        let place = |at: f64| if coarse { at.round() } else { at };
        Thing {
            kind: dice.below(12),
            at: Point::new(place(dice.between(-10.0, 310.0)), place(dice.between(-10.0, 280.0))),
            turn: dice.one_of(&[0.0, 0.0, 0.4, 1.3, 2.9]),
            size: dice.one_of(&[1.0, 1.0, 0.11, 0.3, 0.55, 0.8, 1.7]),
            color: Color::hex(dice.one_of(&colors)),
        }
    }

    /// The same a frame later.
    fn moved(self, dice: &mut Dice) -> Thing {
        match dice.below(4) {
            0 => {
                let by = Vector::new(dice.between(-6.0, 6.0), dice.between(-6.0, 6.0));
                Thing { at: self.at + by, ..self }
            }
            1 => Thing { turn: self.turn + 0.1, ..self },
            _ => self,
        }
    }

    fn draw(&self, sprites: &[Sprite], painter: &mut Painter<'_>) {
        let Thing { kind, at, turn, size, color } = *self;
        let shape = Rect::new(at, Size::new(23.0 * size + 1.0, 17.0 * size + 1.0));
        let pose = Pose::at(at).turned(turn).sized(size);
        match kind {
            0 => painter.fill(&shape, color),
            1 => painter.fill(&Circle::new(at, 14.0 * size), color),
            2 => {
                let mut path = Path::new();
                path.move_to(at);
                path.quad_to(at + Vector::new(30.0, 4.0), at + Vector::new(50.0, 40.0 * size));
                painter.stroke(&path, color, &StrokeStyle::new(1.0 + size));
            }
            3 => painter.opacity(0.6, |painter| {
                painter.fill(&shape, color);
                painter.sprite(&sprites[1], pose);
            }),
            4 => painter.blend(BlendMode::Difference, |painter| {
                painter.fill(&Circle::new(at, 9.0), color);
                painter.sprite(&sprites[0], pose.as_light());
            }),
            5 => painter.sprite(&sprites[0], Pose::from_corner(at)),
            6 => painter.sprite(&sprites[1], pose.as_light()),
            7 => painter.sprite(&sprites[2], pose.tinted(color)),
            8 => painter.sprite(&sprites[2], pose.tinted(color).faded(0.6).as_light()),
            _ => painter.sprite(&sprites[kind as usize % sprites.len()], pose),
        }
    }
}

/// Sprites for a display of `scale`: a tile that fills its box, one that
/// leaves most of it clear, and one that fades.
fn sprites(scale: f64) -> Vec<Sprite> {
    let size = Size::new(37.0, 29.0);
    let middle = Point::new(19.0, 15.0);
    vec![
        Sprite::draw(size, scale, |painter| {
            painter.fill(&painter.visible(), Color::hex("#806040"));
            painter.fill(&Circle::new(middle, 9.0), Color::hex("#ffe3a8"));
        }),
        Sprite::draw(Size::new(60.0, 50.0), scale, |painter| {
            let bar = Rect::new(Point::new(8.0, 20.0), Size::new(31.0, 6.0));
            painter.fill(&bar, Color::hex("#e05030"));
        }),
        Sprite::draw(size, scale, |painter| {
            painter.blur(2.0, |painter| {
                painter.fill(
                    &RoundedRect::new(painter.visible().inset(7.0), 5.0),
                    Color::hex("#ffffff"),
                );
            });
        }),
    ]
}

/// `things` in a scene of `scale`, those from the middle on inside `clip`.
fn scene(things: &[Thing], sprites: &[Sprite], clip: Rect, scale: f64) -> Scene {
    let mut scene = Scene::new(scale);
    let size = Size::new(f64::from(SIDES.0) / scale, f64::from(SIDES.1) / scale);
    let mut painter = Painter::new(&mut scene, Rect::new(Point::default(), size));
    painter.fill(&Circle::new(Point::new(150.0, 100.0), 110.0), Color::hex("#30363d"));
    let (free, cut) = things.split_at(things.len() / 2);
    free.iter().for_each(|thing| thing.draw(sprites, &mut painter));
    painter.clip(&clip, |painter| {
        painter.transform(Transform::scale(0.9), |painter| {
            cut.iter().for_each(|thing| thing.draw(sprites, painter));
        });
    });
    scene
}

fn draw_over(scene: &Scene, data: &mut [u8], damage: &[PixelRect], level: Level) {
    let mut pixels = Pixels::new(data, SIDES.0, SIDES.1, usize::from(SIDES.0) * 4).unwrap();
    let content = Content::Scene { scene, at: (0, 0) };
    let piece = Piece { content, clip: None, opacity: 1.0 };
    Renderer::with_level(level).draw_stack(&[piece], &mut pixels, damage, &CallingThread);
}

fn drawn(scene: &Scene, level: Level) -> Vec<u8> {
    let mut data = vec![7; usize::from(SIDES.0) * usize::from(SIDES.1) * 4];
    draw_over(scene, &mut data, &[PixelRect::sized(SIDES.0, SIDES.1)], level);
    data
}

#[test]
fn a_frame_drawn_where_it_changed_has_the_pixels_of_one_drawn_whole() {
    let mut dice = Dice(0xd1ce);
    let mut many = 0;
    for scale in [1.0, 1.25, 2.0] {
        let sprites = sprites(scale);
        for round in 0..8 {
            let things: Vec<Thing> = (0..8 + 5 * round).map(|_| Thing::of(&mut dice)).collect();
            let later: Vec<Thing> = things.iter().map(|thing| thing.moved(&mut dice)).collect();
            // On whole pixels, between two and amid one.
            let off = dice.one_of(&[0.0, 0.5, 0.3]) / scale;
            let corner = Point::new(20.0 / scale + off, 28.0 / scale + off);
            let clip = Rect::new(corner, Size::new(200.0 / scale, 180.0 / scale));
            let [was, is] = [&things, &later].map(|things| scene(things, &sprites, clip, scale));
            let mut spots = Spots::new(SIDES.0, SIDES.1);
            assert!(is.spots_from(&was, &mut spots));
            let rects = spots.rects();
            many = many.max(rects.len());
            for level in [Level::fallback(), Level::new()] {
                let whole = drawn(&is, level);
                let mut quick = drawn(&was, level);
                draw_over(&is, &mut quick, &rects, level);
                let differ = quick.chunks(4).zip(whole.chunks(4)).position(|(a, b)| a != b);
                if let Some(at) = differ {
                    let (x, y) = (at % usize::from(SIDES.0), at / usize::from(SIDES.0));
                    let own = [&quick, &whole].map(|data| &data[at * 4..][..4]);
                    panic!("({x}, {y}) is {own:?} at {scale}, round {round}, {level:?}");
                }
            }
        }
    }
    assert!(many > 30, "{many} parts at most");
}
