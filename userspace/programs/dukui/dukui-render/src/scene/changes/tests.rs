// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use vello_common::color::AlphaColor;
use vello_common::fearless_simd::Level;
use vello_common::kurbo::{Circle, Rect, Shape as _};

use super::super::{BlendMode, FillRule};
use super::*;
use crate::tiles::{CallingThread, Pixels, Renderer};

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
    Shadow {
        place: Rect,
        sigma: f64,
    },
    Clip(Rect, Vec<Part>),
    Layer(f32, BlendMode, Vec<Part>),
    Blur(f64, Vec<Part>),
    Moved((i32, i32), Vec<Part>),
}

fn geometry(round: bool, place: Rect) -> Geometry {
    if round {
        let circle = Circle::new(place.center(), place.width().min(place.height()) / 2.0);
        Geometry::Path(Arc::new(circle.to_path(0.1)))
    } else {
        Geometry::Rect(place)
    }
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
        let kinds = if depth == 0 { 6 } else { 10 };
        match self.below(kinds) {
            0..=4 => Part::Shape { round: self.below(2) == 0, place, color },
            5 => Part::Shadow { place, sigma: 1.0 + self.below(5) as f64 },
            6 => Part::Clip(place, self.parts(depth - 1, 5)),
            7 => {
                let blend = [BlendMode::Normal, BlendMode::Multiply, BlendMode::Difference];
                let blend = blend[self.below(3) as usize];
                Part::Layer(0.25 * (1 + self.below(4)) as f32, blend, self.parts(depth - 1, 5))
            }
            8 => Part::Blur(0.5 + self.below(4) as f64, self.parts(depth - 1, 4)),
            _ => {
                let by = [11, 9].map(|most| self.below(most) as i32 - 4);
                Part::Moved((by[0], by[1]), self.parts(depth - 1, 5))
            }
        }
    }

    fn parts(&mut self, depth: u32, most: u64) -> Vec<Part> {
        (0..=self.below(most)).map(|_| self.part(depth)).collect()
    }

    /// Changes one thing of `parts`, or of a group in it.
    fn change(&mut self, parts: &mut Vec<Part>, depth: u32) {
        let at = self.below(parts.len().max(1) as u64) as usize;
        if let Some(
            Part::Clip(_, inside)
            | Part::Layer(_, _, inside)
            | Part::Blur(_, inside)
            | Part::Moved(_, inside),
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
    for _ in 0..200 {
        let old = dice.parts(3, 14);
        let mut new = old.clone();
        for _ in 0..=dice.below(4) {
            dice.change(&mut new, 3);
        }
        damage_on(SMALL, &old, &new);
    }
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
