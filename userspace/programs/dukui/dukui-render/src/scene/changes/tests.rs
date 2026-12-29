// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::OnceLock;

use vello_common::color::AlphaColor;
use vello_common::fearless_simd::Level;
use vello_common::kurbo::{Circle, Rect, Shape as _};

use super::super::{BlendMode, FillRule};
use super::*;
use crate::color::Color;
use crate::compose::{Composer, Mode};
use crate::geometry::{self, Point, RoundedRect, Size};
use crate::painter::Painter;
use crate::sprite::{Pose, Sprite};
use crate::stroke::StrokeStyle;
use crate::tiles::{CallingThread, Content, Piece, Pixels, Renderer};

/// The size of the pictures, and of those of the parts made by chance.
const SIDES: (u16, u16) = (160, 120);
const SMALL: (u16, u16) = (64, 48);

/// What a scene is recorded from, so that a test changes one part of it.
#[derive(Clone, Debug)]
enum Part {
    /// A square, or a circle, of a color.
    Shape {
        round: bool,
        place: Rect,
        color: [f32; 4],
    },
    /// A line from one corner of a place to the other, bent to a side.
    Line {
        place: Rect,
        bent: f64,
        wide: f64,
    },
    Shadow {
        place: Rect,
        sigma: f64,
    },
    Clip(Rect, Vec<Part>),
    Layer(f32, BlendMode, Vec<Part>),
    Blur(f64, Vec<Part>),
    Moved((i32, i32), Vec<Part>),
    /// The first of two sprites or the second, turned about its middle.
    Sprite {
        second: bool,
        middle: Point,
        turn: f64,
        light: bool,
    },
    Known(u64, Vec<Part>),
    /// What a live scene shows, in a view of whole pixels.
    Live(LiveScene, Rect),
    /// What is inside, moved into such a view and cut to it.
    View(Rect, Vec<Part>),
}

/// A sprite that every scene shares, as one is told by its pixels in memory.
fn sprite(second: bool) -> &'static Sprite {
    static SPRITES: OnceLock<[Sprite; 2]> = OnceLock::new();
    let sprites = SPRITES.get_or_init(|| {
        let sized = |height: f64, draw: fn(&mut Painter<'_>)| {
            Sprite::draw(Size::new(13.0, height), 1.0, draw)
        };
        let wide = sized(9.0, |painter| {
            let shape = RoundedRect::new(painter.visible(), 3.0);
            painter.fill(&shape, Color::hex("#ff8040"));
        });
        let round = sized(13.0, |painter| {
            let disc = geometry::Circle::new(Point::new(6.5, 6.5), 6.0);
            painter.fill(&disc, Color::hex("#3060ff"));
        });
        [wide, round]
    });
    &sprites[usize::from(second)]
}

fn geometry(round: bool, place: Rect) -> Geometry {
    if round {
        let circle = Circle::new(place.center(), place.width().min(place.height()) / 2.0);
        Geometry::Path(Arc::new(circle.to_path(0.1)))
    } else {
        Geometry::Rect(place)
    }
}

/// All that a small picture shows.
fn all() -> geometry::Rect {
    rect(Rect::new(0.0, 0.0, SMALL.0.into(), SMALL.1.into()))
}

fn rect(place: Rect) -> geometry::Rect {
    let size = Size::new(place.width(), place.height());
    geometry::Rect::new(Point::new(place.x0, place.y0), size)
}

fn record(scene: &mut Scene, parts: &[Part]) {
    for part in parts {
        let (kind, inside) = match part {
            Part::Shape { round, place, color } => {
                let brush = Brush::Solid(AlphaColor::new(*color));
                let geometry = geometry(*round, *place);
                scene.fill(Fill { geometry, rule: FillRule::NonZero, brush });
                continue;
            }
            Part::Line { place, bent, wide } => {
                let mut path = crate::geometry::Path::new();
                path.move_to(Point::new(place.x0, place.y0));
                path.quad_to(Point::new(place.x0 + bent, place.y1), Point::new(place.x1, place.y1));
                let style = StrokeStyle::new(*wide);
                Painter::new(scene, all()).stroke(&path, Color::hex("#a0ffc0"), &style);
                continue;
            }
            Part::Shadow { place, sigma } => {
                let color = AlphaColor::new([0.0, 0.0, 0.0, 0.5]);
                scene.shadow(Shadow { geometry: geometry(false, *place), color, sigma: *sigma });
                continue;
            }
            Part::Clip(place, inside) => (GroupKind::Clip(geometry(true, *place)), inside),
            Part::Layer(opacity, blend, inside) => {
                (GroupKind::Layer { opacity: *opacity, blend: *blend, mask: None }, inside)
            }
            Part::Blur(sigma, inside) => (GroupKind::Blur { sigma: *sigma }, inside),
            Part::Moved(by, inside) => (GroupKind::Moved { by: *by }, inside),
            Part::Known(id, inside) => (GroupKind::Part { id: *id }, inside),
            Part::View(place, inside) => {
                scene.begin(GroupKind::Moved { by: (place.x0 as i32, place.y0 as i32) });
                let own = Rect::new(0.0, 0.0, place.width(), place.height());
                scene.begin(GroupKind::Clip(geometry(false, own)));
                record(scene, inside);
                scene.end();
                scene.end();
                continue;
            }
            Part::Live(live, place) => {
                Painter::new(scene, all()).live(live, rect(*place));
                continue;
            }
            Part::Sprite { second, middle, turn, light } => {
                let pose = Pose::at(*middle).turned(*turn);
                let pose = if *light { pose.as_light() } else { pose };
                Painter::new(scene, all()).sprite(sprite(*second), pose);
                continue;
            }
        };
        scene.begin(kind);
        record(scene, inside);
        scene.end();
    }
}

fn scene(parts: &[Part]) -> Scene {
    let mut scene = Scene::new(1.0);
    record(&mut scene, parts);
    scene
}

fn drawn(scene: &Scene, (width, height): (u16, u16)) -> Vec<u8> {
    let stride = usize::from(width) * 4;
    let mut data = vec![0; stride * usize::from(height)];
    let mut pixels = Pixels::new(&mut data, width, height, stride).unwrap();
    Renderer::with_level(Level::fallback()).draw(scene, &mut pixels, None, &CallingThread);
    data
}

fn damage(old: &[Part], new: &[Part]) -> Damage {
    damage_on(SIDES, old, new)
}

/// The damage between scenes of `old` and `new`, which holds each pixel in
/// which pictures of the size `sides` differ.
fn damage_on(sides: (u16, u16), old: &[Part], new: &[Part]) -> Damage {
    damage_moved(sides, old, 0, new)
}

/// The same, where the scene of `old` is `down` pixels further down.
fn damage_moved(sides: (u16, u16), old: &[Part], down: i32, new: &[Part]) -> Damage {
    let new_scene = scene(new);
    let damage = new_scene.changes_from_moved(&scene(old), down).unwrap();
    let old_scene = scene(&[Part::Moved((0, down), old.to_vec())]);
    let (before, after) = (drawn(&old_scene, sides), drawn(&new_scene, sides));
    let (before, after) = (before.as_chunks::<4>().0, after.as_chunks::<4>().0);
    let pixels = before.iter().zip(after);
    for (index, _) in pixels.enumerate().filter(|(_, (before, after))| before != after) {
        let width = usize::from(sides.0);
        let (x, y) = ((index % width) as u16, (index / width) as u16);
        let pixel = PixelRect { x, y, width: 1, height: 1 };
        assert!(
            damage.rects().iter().any(|rect| rect.contains(&pixel)),
            "({x}, {y}) changed outside {damage:?}\nfrom {old:?}\nto {new:?}"
        );
    }
    damage
}

/// The spots between scenes of `old` and `new`, which are all that has to be
/// drawn of the new one over the old.
fn spots_on(sides: (u16, u16), old: &[Part], new: &[Part]) -> Spots {
    let (old_scene, new_scene) = (scene(old), scene(new));
    let mut spots = Spots::new(sides.0, sides.1);
    assert!(new_scene.spots_from(&old_scene, &mut spots));
    let mut data = drawn(&old_scene, sides);
    let mut pixels = Pixels::new(&mut data, sides.0, sides.1, usize::from(sides.0) * 4).unwrap();
    let piece = Piece {
        content: Content::Scene { scene: &new_scene, at: (0, 0) },
        clip: None,
        opacity: 1.0,
    };
    let renderer = Renderer::with_level(Level::fallback());
    renderer.draw_stack(&[piece], &mut pixels, &spots.rects(), &CallingThread);
    assert!(data == drawn(&new_scene, sides), "{spots:?}\nfrom {old:?}\nto {new:?}");
    spots
}

fn square(x: f64, y: f64) -> Part {
    let place = Rect::new(x, y, x + 10.0, y + 10.0);
    Part::Shape { round: false, place, color: [1.0, 0.0, 0.0, 1.0] }
}

/// Numbers that are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    fn part(&mut self, depth: u32) -> Part {
        let mut number = |most: u64| self.below(most) as f64;
        let (x, y) = (number(60) - 8.0, number(46) - 8.0);
        let place = Rect::new(x, y, x + 3.0 + number(24), y + 3.0 + number(20));
        let color = [number(5) / 4.0, number(5) / 4.0, number(5) / 4.0, 0.5 + number(2) / 2.0];
        let color = color.map(|channel| channel as f32);
        let kinds = if depth == 0 { 8 } else { 13 };
        match self.below(kinds) {
            0..=4 => Part::Shape { round: self.below(2) == 0, place, color },
            5 => Part::Shadow { place, sigma: 1.0 + self.below(5) as f64 },
            6 => Part::Sprite {
                second: self.below(2) == 0,
                middle: Point::new(x + self.below(4) as f64 / 4.0, y),
                turn: self.below(3) as f64 / 2.0,
                light: self.below(4) == 0,
            },
            7 => Part::Line { place, bent: self.below(9) as f64 * 3.0 - 4.0, wide: 1.25 },
            8 => Part::Clip(place, self.parts(depth - 1, 5)),
            9 => {
                let blend = [BlendMode::Normal, BlendMode::Multiply, BlendMode::Difference];
                let blend = blend[self.below(3) as usize];
                Part::Layer(0.25 * (1 + self.below(4)) as f32, blend, self.parts(depth - 1, 5))
            }
            10 => Part::Blur(0.5 + self.below(4) as f64, self.parts(depth - 1, 4)),
            11 => Part::Known(self.below(6), self.parts(depth - 1, 4)),
            _ => {
                let by = [11, 9].map(|most| self.below(most) as i32 - 4);
                Part::Moved((by[0], by[1]), self.parts(depth - 1, 5))
            }
        }
    }

    fn parts(&mut self, depth: u32, most: u64) -> Vec<Part> {
        (0..=self.below(most)).map(|_| self.part(depth)).collect()
    }

    /// `parts` with `one` somewhere among them, or in a group of them.
    fn with(&mut self, mut parts: Vec<Part>, one: Part) -> Vec<Part> {
        let at = self.below(parts.len() as u64 + 1) as usize;
        if let Some(
            Part::Clip(_, inside)
            | Part::Layer(_, _, inside)
            | Part::Blur(_, inside)
            | Part::Moved(_, inside)
            | Part::Known(_, inside),
        ) = parts.get_mut(at)
        {
            *inside = self.with(std::mem::take(inside), one);
        } else {
            parts.insert(at, one);
        }
        parts
    }

    /// Changes one thing of `parts`, or of a group in it.
    fn change(&mut self, parts: &mut Vec<Part>, depth: u32) {
        let at = self.below(parts.len().max(1) as u64) as usize;
        if let Some(
            Part::Clip(_, inside)
            | Part::Layer(_, _, inside)
            | Part::Blur(_, inside)
            | Part::Moved(_, inside)
            | Part::Known(_, inside),
        ) = parts.get_mut(at)
            && self.below(3) > 0
        {
            return self.change(inside, depth.saturating_sub(1));
        }
        match self.below(4) {
            0 if !parts.is_empty() => drop(parts.remove(at)),
            1 if !parts.is_empty() => {
                let other = self.below(parts.len() as u64) as usize;
                parts.swap(at, other);
            }
            2 if !parts.is_empty() => parts[at] = self.part(depth),
            _ => parts.insert(at, self.part(depth)),
        }
    }
}

#[test]
fn every_pixel_that_differs_is_in_the_damage() {
    let mut dice = Dice(0x5eed);
    for _ in 0..100 {
        let old = dice.parts(3, 14);
        let mut new = old.clone();
        for _ in 0..=dice.below(4) {
            dice.change(&mut new, 3);
        }
        damage_on(SMALL, &old, &new);
        spots_on(SMALL, &old, &new);
    }
}

#[test]
fn a_line_aslant_and_a_turned_sprite_mark_little_of_the_box_round_them() {
    let line = |by: f64| {
        let place = Rect::new(10.0 + by, 5.0, 130.0 + by, 115.0);
        Part::Line { place, bent: 60.0, wide: 2.0 }
    };
    let area = |spots: &Spots| spots.rects().iter().map(PixelRect::area).sum::<u64>();
    let spots = spots_on(SIDES, &[line(0.0)], &[line(0.5)]);
    assert!(area(&spots) < 120 * 110 / 4, "{} pixels", area(&spots));
    let turned = |turn: f64| Part::Sprite {
        second: false,
        middle: Point::new(80.0, 60.0),
        turn,
        light: false,
    };
    let spots = spots_on(SIDES, &[turned(0.7)], &[turned(0.75)]);
    assert!(area(&spots) < 24 * 20, "{} pixels", area(&spots));
}

/// A live scene shows what the same things recorded in its place do, in any
/// group, and of a frame in which it shows other things no pixel changes but
/// those it marks.
#[test]
fn a_live_scene_is_drawn_in_its_place_and_marks_what_it_changes() {
    let mut dice = Dice(0x11fe);
    let renderer = Renderer::with_level(Level::fallback());
    for round in 0..50 {
        let [x, y] = [30, 20].map(|most| dice.below(most) as f64 - 5.0);
        let (width, height) = (10.0 + dice.below(40) as f64, 8.0 + dice.below(30) as f64);
        let place = Rect::new(x, y, x + width, y + height);
        let around = dice.parts(3, 8);
        let old = dice.parts(2, 8);
        let mut new = old.clone();
        for _ in 0..=dice.below(4) {
            dice.change(&mut new, 2);
        }
        let live = LiveScene::new(1.0);
        // The same place among the same parts, whatever is put there.
        let seed = dice.0;
        let among = |one: Part| scene(&Dice(seed).with(around.clone(), one));
        let base = Arc::new(among(Part::Live(live.clone(), place)));
        let mut data = vec![0; usize::from(SMALL.0) * usize::from(SMALL.1) * 4];
        let mut composer = Composer::new(SMALL.0, SMALL.1, base, 0);
        for (frame, inside) in [&old, &new].into_iter().enumerate() {
            composer.show_live(&live, Arc::new(scene(inside)));
            let rects = composer.sample(frame as u64).rects();
            let stride = usize::from(SMALL.0) * 4;
            let mut pixels = Pixels::new(&mut data, SMALL.0, SMALL.1, stride).unwrap();
            composer.draw(&renderer, &mut pixels, &rects, Mode::Layers, &CallingThread);
            let anew = drawn(&among(Part::View(place, inside.clone())), SMALL);
            assert!(data == anew, "round {round}, frame {frame}");
        }
    }
}

#[test]
fn a_live_scene_that_is_turned_or_scaled_shows_its_pixels_so() {
    let live = LiveScene::new(1.0);
    let place = Rect::new(4.0, 3.0, 44.0, 33.0);
    let mut base = Scene::new(1.0);
    let turn = geometry::Transform::rotate(0.1);
    let mut painter = Painter::new(&mut base, all());
    painter.transform(turn, |painter| painter.live(&live, rect(place)));
    let mut composer = Composer::new(SMALL.0, SMALL.1, Arc::new(base), 0);
    composer.sample(0);
    let view = Rect::new(0.0, 0.0, 40.0, 30.0);
    let color = [0.0, 0.5, 1.0, 1.0];
    let ground = Part::Shape { round: false, place: view, color };
    composer.show_live(&live, Arc::new(scene(&[ground, square(5.0, 5.0)])));
    let rects = composer.sample(1).rects();
    let mut data = drawn(&Scene::new(1.0), SMALL);
    let mut pixels = Pixels::new(&mut data, SMALL.0, SMALL.1, 256).unwrap();
    let renderer = Renderer::with_level(Level::fallback());
    composer.draw(&renderer, &mut pixels, &rects, Mode::Layers, &CallingThread);
    let sprite = Sprite::draw(Size::new(40.0, 30.0), 1.0, |painter| {
        painter.fill(&painter.visible(), Color::srgb(0.0, 0.5, 1.0));
        painter.fill(&rect(Rect::new(5.0, 5.0, 15.0, 15.0)), Color::srgb(1.0, 0.0, 0.0));
    });
    let mut same = Scene::new(1.0);
    Painter::new(&mut same, all()).transform(turn, |painter| {
        painter.sprite(&sprite, Pose::from_corner(Point::new(4.0, 3.0)));
    });
    assert!(data == drawn(&same, SMALL));
}

#[test]
fn a_live_scene_marks_only_what_moves_in_it_where_it_shows() {
    let live = LiveScene::new(1.0);
    let place = Rect::new(20.0, 10.0, 60.0, 40.0);
    let base = scene(&[Part::Moved((2, 1), vec![Part::Live(live.clone(), place)])]);
    let mut composer = Composer::new(SMALL.0, SMALL.1, Arc::new(base), 0);
    composer.show_live(&live, Arc::new(scene(&[square(0.0, 0.0), square(20.0, 10.0)])));
    composer.sample(0);
    assert!(composer.sample(1).rects().is_empty(), "nothing changes by itself");
    composer.show_live(&live, Arc::new(scene(&[square(0.0, 0.0), square(20.0, 10.0)])));
    assert!(composer.sample(2).rects().is_empty(), "the same again changes nothing");
    composer.show_live(&live, Arc::new(scene(&[square(0.0, 0.0), square(24.0, 10.0)])));
    // The second square, from x 42 and y 21 on, and 4 pixels on.
    let around = PixelRect { x: 40, y: 20, width: 20, height: 12 };
    assert_eq!(composer.sample(3).rects(), [around]);
}

#[test]
fn of_many_things_that_move_each_leaves_and_marks_its_own_place() {
    let things = |by: f64| -> Vec<Part> {
        let known = |number: u64| {
            let at = Point::new(20.0 + 30.0 * (number % 5) as f64, 20.0 * (1 + number / 5) as f64);
            let middle = Point::new(at.x + by, at.y);
            let sprite =
                Part::Sprite { second: number.is_multiple_of(2), middle, turn: by, light: false };
            Part::Known(number, vec![sprite])
        };
        let mut things: Vec<Part> = (0..20).map(known).collect();
        things.push(square(2.0, 100.0));
        things
    };
    let (old, mut new) = (things(0.0), things(1.0));
    // One goes and another comes, which leaves the rest what they are.
    new.remove(3);
    new.insert(12, Part::Known(77, vec![square(140.0, 105.0)]));
    let spots = spots_on(SIDES, &old, &new);
    let area: u64 = spots.rects().iter().map(PixelRect::area).sum();
    assert!(area < 21 * 24 * 20, "{area} pixels");
    let still = PixelRect { x: 2, y: 100, width: 10, height: 10 };
    assert!(spots.rects().iter().all(|rect| rect.intersect(&still).is_none()), "{spots:?}");
}

#[test]
fn a_thing_that_only_comes_marks_nothing_else_however_many_there_are() {
    let old: Vec<Part> = (0..300).map(|n| Part::Known(n, vec![square(40.0, 40.0)])).collect();
    let mut new = old.clone();
    new.insert(0, Part::Known(1000, vec![square(100.0, 8.0)]));
    let spots = spots_on(SIDES, &old, &new);
    assert_eq!(spots.rects(), [PixelRect { x: 96, y: 4, width: 16, height: 16 }]);
}

#[test]
fn a_scene_recorded_again_the_same_has_no_damage() {
    let parts = Dice(7).parts(3, 30);
    assert!(damage(&parts, &parts).is_empty());
}

#[test]
fn two_changes_far_apart_are_two_small_places() {
    let row = |x| Part::Clip(Rect::new(0.0, 0.0, 80.0, 30.0), vec![square(x, 5.0)]);
    let still = |count: u32| (0..count).map(|at| square(f64::from(at % 9) * 12.0, 50.0));
    let parts = |x| -> Vec<Part> {
        [row(x)].into_iter().chain(still(200)).chain([square(100.0 + x, 100.0)]).collect()
    };
    let damage = damage(&parts(20.0), &parts(22.0));
    assert!(damage.rects().iter().all(|rect| rect.area() <= 16 * 14), "{damage:?}");
    assert_eq!(damage.rects().len(), 2, "{damage:?}");
}

#[test]
fn a_change_in_what_is_drawn_moved_is_damaged_where_it_shows() {
    let row = |x: f64, y: i32| Part::Moved((30, y), vec![square(0.0, 0.0), square(x, 0.0)]);
    let rows = |x| vec![row(40.0, 0), Part::Moved((0, 20), vec![row(x, 20)]), row(60.0, 80)];
    assert!(damage(&rows(20.0), &rows(20.0)).is_empty());
    let damage = damage(&rows(20.0), &rows(22.0));
    let [rect] = damage.rects() else { panic!("{damage:?}") };
    // From (50, 40) on, with a pixel around it for soft edges.
    let place = PixelRect { x: 49, y: 39, width: 14, height: 12 };
    assert!(place.contains(rect), "{rect:?}");
}

/// The scene that `parts` make `down` pixels further down, as a list that
/// is recorded from a row further up has the rows it had drawn already.
fn further_down(parts: &[Part], down: i32) -> Vec<Part> {
    let further = |part: &Part| match part {
        Part::Moved((x, y), inside) => Part::Moved((*x, y + down), inside.clone()),
        Part::Shape { round, place, color } => {
            let place = *place + vello_common::kurbo::Vec2::new(0.0, f64::from(down));
            Part::Shape { round: *round, place, color: *color }
        }
        part => Part::Moved((0, down), vec![part.clone()]),
    };
    parts.iter().map(further).collect()
}

#[test]
fn rows_that_are_further_down_with_all_others_are_the_same_rows() {
    let row = |at: i32| Part::Moved((0, 12 * at), vec![square(4.0, 0.0), square(20.0, 1.0)]);
    let old: Vec<Part> = [square(40.0, 30.0)].into_iter().chain((0..4).map(row)).collect();
    let mut new = further_down(&old, 24);
    assert!(damage_moved(SIDES, &old, 24, &new).is_empty());
    // Two rows come before them, and one goes.
    new.splice(1..1, [row(0), row(1)]);
    new.pop();
    let damage = damage_moved(SIDES, &old, 24, &new);
    // The bounds of a shape are up to a pixel wider than it.
    let rows: Vec<(u16, u32)> = damage.rects().iter().map(|rect| (rect.y, rect.bottom())).collect();
    assert!(rows.iter().all(|(top, bottom)| *bottom <= 25 || *top >= 59), "{rows:?}");
    // And those that stay where they were are others.
    assert!(!damage_moved(SIDES, &old, 24, &old).is_empty());
}

#[test]
fn every_pixel_that_differs_from_a_scene_further_down_is_in_the_damage() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    for _ in 0..400 {
        let old = dice.parts(2, 8);
        let down = dice.below(21) as i32 - 10;
        let mut new = further_down(&old, down);
        for _ in 0..dice.below(3) {
            dice.change(&mut new, 2);
        }
        damage_moved(SMALL, &old, down, &new);
    }
}

#[test]
fn what_comes_and_goes_and_changes_its_order_is_damaged_where_it_is() {
    let parts = [square(0.0, 0.0), square(5.0, 5.0), square(100.0, 0.0)];
    let one = |at: usize| vec![parts[at].clone()];
    let without = [one(0), one(2)].concat();
    let swapped = [one(1), one(0), one(2)].concat();
    let around = PixelRect { x: 0, y: 0, width: 17, height: 17 };
    for other in [without, swapped] {
        for (old, new) in [(&parts[..], &other[..]), (&other, &parts)] {
            let damage = damage(old, new);
            let [rect] = damage.rects() else { panic!("{damage:?}") };
            assert!(around.contains(rect), "{rect:?}");
        }
    }
}

#[test]
fn a_change_in_a_blur_spreads_over_all_of_it() {
    let blur = |x| vec![Part::Blur(3.0, vec![square(40.0, 40.0), square(x, 40.0)])];
    let damage = damage(&blur(60.0), &blur(61.0));
    let whole = PixelRect { x: 40, y: 40, width: 31, height: 10 };
    assert!(damage.rects().iter().any(|rect| rect.contains(&whole)), "{damage:?}");
}

#[test]
fn scenes_that_share_little_end_soon_and_are_damaged_all_over() {
    let parts = |x: f64| -> Vec<Part> {
        (0..3_000_u32)
            .map(|at| square(f64::from(at % 150) + x, f64::from(at / 150) * 5.0))
            .collect()
    };
    let damage = damage(&parts(0.0), &parts(0.5));
    let all = PixelRect { x: 0, y: 0, width: 160, height: 105 };
    assert!(damage.rects().iter().any(|rect| rect.contains(&all)), "{damage:?}");
}

#[test]
fn another_scale_may_change_every_pixel() {
    assert_eq!(Scene::new(2.0).changes_from(&Scene::new(1.0)), None);
}
