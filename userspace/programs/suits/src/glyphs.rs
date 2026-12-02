// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shapes on a card that no font holds: the four suits, the crown, the
//! crescent and the plume of the court cards, and where the pips of each
//! rank stand.
//!
//! A [`Shape`] is drawn in a box from -0.5 to 0.5 in both directions, as
//! the approved mockup draws them, from outlines of straight lines (the
//! curves are cut into short ones when the shape is made). [`Shape::cover`]
//! says how much of each pixel of a box of any size the shape covers, and
//! [`Shape::paint`] puts a color over those pixels.

use std::f32::consts::TAU;

use window_frame::{Canvas, Colour, Rect};

use crate::cards::Suit;

/// How many straight lines a curve is cut into.
const CURVE: usize = 14;
/// How many rows of samples a pixel's rows are cut into.
const ROWS: usize = 4;

type Outline = Vec<(f32, f32)>;

/// An outline made of curves and lines, built from its first point.
struct Pen {
    points: Outline,
}

impl Pen {
    fn at(x: f32, y: f32) -> Pen {
        Pen { points: vec![(x, y)] }
    }

    fn line(mut self, x: f32, y: f32) -> Pen {
        self.points.push((x, y));
        self
    }

    fn cubic(mut self, c1: (f32, f32), c2: (f32, f32), end: (f32, f32)) -> Pen {
        let start = self.points.last().copied().unwrap_or(end);
        for step in 1..=CURVE {
            let t = step as f32 / CURVE as f32;
            let u = 1.0 - t;
            let along = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            self.points
                .push((along(start.0, c1.0, c2.0, end.0), along(start.1, c1.1, c2.1, end.1)));
        }
        self
    }

    fn quad(mut self, control: (f32, f32), end: (f32, f32)) -> Pen {
        let start = self.points.last().copied().unwrap_or(end);
        for step in 1..=CURVE {
            let t = step as f32 / CURVE as f32;
            let u = 1.0 - t;
            self.points.push((
                u * u * start.0 + 2.0 * u * t * control.0 + t * t * end.0,
                u * u * start.1 + 2.0 * u * t * control.1 + t * t * end.1,
            ));
        }
        self
    }

    fn done(self) -> Outline {
        self.points
    }
}

/// A circle as an outline.
fn circle(x: f32, y: f32, radius: f32) -> Outline {
    (0..32)
        .map(|step| {
            let angle = step as f32 / 32.0 * TAU;
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
        .collect()
}

/// A shape: what is in any of the outlines `add`, less what is in any of
/// `cut`.
#[derive(Clone, Debug)]
pub struct Shape {
    add: Vec<Outline>,
    cut: Vec<Outline>,
}

impl Shape {
    /// The shape of `suit`.
    #[must_use]
    pub fn suit(suit: Suit) -> Shape {
        let add = match suit {
            Suit::Hearts => vec![
                Pen::at(0.0, 0.46)
                    .cubic((-0.16, 0.30), (-0.50, 0.10), (-0.50, -0.14))
                    .cubic((-0.50, -0.40), (-0.18, -0.50), (0.0, -0.26))
                    .cubic((0.18, -0.50), (0.50, -0.40), (0.50, -0.14))
                    .cubic((0.50, 0.10), (0.16, 0.30), (0.0, 0.46))
                    .done(),
            ],
            Suit::Diamonds => vec![
                Pen::at(0.0, -0.5)
                    .quad((0.14, -0.2), (0.38, 0.0))
                    .quad((0.14, 0.2), (0.0, 0.5))
                    .quad((-0.14, 0.2), (-0.38, 0.0))
                    .quad((-0.14, -0.2), (0.0, -0.5))
                    .done(),
            ],
            Suit::Spades => vec![
                Pen::at(0.0, -0.48)
                    .cubic((0.16, -0.30), (0.50, -0.12), (0.50, 0.10))
                    .cubic((0.50, 0.34), (0.24, 0.40), (0.07, 0.24))
                    .line(0.15, 0.48)
                    .line(-0.15, 0.48)
                    .line(-0.07, 0.24)
                    .cubic((-0.24, 0.40), (-0.50, 0.34), (-0.50, 0.10))
                    .cubic((-0.50, -0.12), (-0.16, -0.30), (0.0, -0.48))
                    .done(),
            ],
            Suit::Clubs => vec![
                circle(0.0, -0.22, 0.2),
                circle(-0.22, 0.08, 0.2),
                circle(0.22, 0.08, 0.2),
                circle(0.0, 0.0, 0.12),
                vec![(0.0, 0.06), (0.15, 0.48), (-0.15, 0.48)],
            ],
        };
        Shape { add, cut: Vec::new() }
    }

    /// The king's three-point crown with its jewels.
    #[must_use]
    pub fn crown() -> Shape {
        let band = vec![
            (-0.5, 0.3),
            (-0.5, -0.2),
            (-0.25, 0.05),
            (0.0, -0.35),
            (0.25, 0.05),
            (0.5, -0.2),
            (0.5, 0.3),
        ];
        Shape {
            add: vec![
                band,
                circle(-0.5, -0.27, 0.08),
                circle(0.0, -0.42, 0.08),
                circle(0.5, -0.27, 0.08),
            ],
            cut: Vec::new(),
        }
    }

    /// The queen's crescent.
    #[must_use]
    pub fn crescent() -> Shape {
        Shape { add: vec![circle(0.0, 0.0, 0.38)], cut: vec![circle(0.16, -0.1, 0.32)] }
    }

    /// The jack's plume.
    #[must_use]
    pub fn plume() -> Shape {
        let leaf = Pen::at(-0.28, 0.42)
            .cubic((-0.35, -0.05), (0.05, -0.4), (0.32, -0.46))
            .cubic((0.25, -0.1), (0.05, 0.2), (-0.28, 0.42))
            .done();
        Shape { add: vec![leaf], cut: Vec::new() }
    }

    /// How much of each pixel of a box `side` pixels across, a row after
    /// another, the shape covers when its own box is laid over that box
    /// with its middle at (`across`, `down`) pixels from the box's top
    /// left, scaled to `size` pixels.
    #[must_use]
    pub fn cover(&self, side: i32, across: f32, down: f32, size: f32) -> Vec<u8> {
        let side = side.max(0) as usize;
        let place = |outline: &Outline| -> Outline {
            outline.iter().map(|&(x, y)| (across + x * size, down + y * size)).collect()
        };
        let mut total = vec![0.0_f32; side * side];
        for outline in &self.add {
            let part = rasterize(&place(outline), side);
            for (all, one) in total.iter_mut().zip(part) {
                *all = all.max(one);
            }
        }
        for outline in &self.cut {
            let part = rasterize(&place(outline), side);
            for (all, one) in total.iter_mut().zip(part) {
                *all *= 1.0 - one;
            }
        }
        total.into_iter().map(|share| (share * 255.0 + 0.5) as u8).collect()
    }

    /// Paints the shape in `colour` with its middle at (`x`, `y`) of the
    /// canvas, scaled to `size` pixels.
    pub fn paint(&self, canvas: &mut Canvas<'_>, x: f32, y: f32, size: f32, colour: Colour) {
        let side = size.ceil() as i32 + 2;
        let left = (x - side as f32 / 2.0).floor() as i32;
        let top = (y - side as f32 / 2.0).floor() as i32;
        let cover = self.cover(side, x - left as f32, y - top as f32, size);
        canvas.mask(Rect::new(left, top, side, side), &cover, colour);
    }
}

/// How much of each pixel of a `side` by `side` box the inside of
/// `outline` covers, by its even-odd rule, a row after another.
fn rasterize(outline: &Outline, side: usize) -> Vec<f32> {
    let mut covers = vec![0.0_f32; side * side];
    if outline.len() < 3 {
        return covers;
    }
    let mut crossings: Vec<f32> = Vec::new();
    for row in 0..side {
        for sample in 0..ROWS {
            let y = row as f32 + (sample as f32 + 0.5) / ROWS as f32;
            crossings.clear();
            for (from, to) in outline.iter().zip(outline.iter().cycle().skip(1)) {
                if (from.1 <= y) != (to.1 <= y) {
                    crossings.push(from.0 + (y - from.1) / (to.1 - from.1) * (to.0 - from.0));
                }
            }
            crossings.sort_by(f32::total_cmp);
            for pair in crossings.as_chunks::<2>().0 {
                let (start, end) = (pair[0].max(0.0), pair[1].min(side as f32));
                let first = start.floor() as usize;
                let last = (end.ceil() as usize).min(side);
                for column in first..last {
                    let share = end.min(column as f32 + 1.0) - start.max(column as f32);
                    if share > 0.0 {
                        covers[row * side + column] += share / ROWS as f32;
                    }
                }
            }
        }
    }
    covers.iter_mut().for_each(|share| *share = share.min(1.0));
    covers
}

/// Where the pips of a card of `rank`, 2 to 10, stand: across from -1 to 1
/// and down from 0 at the top pip's place to 1 at the bottom's.
#[must_use]
pub fn pips(rank: u8) -> &'static [(f32, f32)] {
    const THIRD: f32 = 1.0 / 3.0;
    const SIXTH: f32 = 1.0 / 6.0;
    match rank {
        2 => &[(0.0, 0.0), (0.0, 1.0)],
        3 => &[(0.0, 0.0), (0.0, 0.5), (0.0, 1.0)],
        4 => &[(-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (1.0, 1.0)],
        5 => &[(-1.0, 0.0), (1.0, 0.0), (0.0, 0.5), (-1.0, 1.0), (1.0, 1.0)],
        6 => &[(-1.0, 0.0), (1.0, 0.0), (-1.0, 0.5), (1.0, 0.5), (-1.0, 1.0), (1.0, 1.0)],
        7 => &[
            (-1.0, 0.0),
            (1.0, 0.0),
            (0.0, 0.25),
            (-1.0, 0.5),
            (1.0, 0.5),
            (-1.0, 1.0),
            (1.0, 1.0),
        ],
        8 => &[
            (-1.0, 0.0),
            (1.0, 0.0),
            (0.0, 0.25),
            (-1.0, 0.5),
            (1.0, 0.5),
            (0.0, 0.75),
            (-1.0, 1.0),
            (1.0, 1.0),
        ],
        9 => &[
            (-1.0, 0.0),
            (1.0, 0.0),
            (-1.0, THIRD),
            (1.0, THIRD),
            (0.0, 0.5),
            (-1.0, 2.0 * THIRD),
            (1.0, 2.0 * THIRD),
            (-1.0, 1.0),
            (1.0, 1.0),
        ],
        10 => &[
            (-1.0, 0.0),
            (1.0, 0.0),
            (0.0, SIXTH),
            (-1.0, THIRD),
            (1.0, THIRD),
            (-1.0, 2.0 * THIRD),
            (1.0, 2.0 * THIRD),
            (0.0, 5.0 * SIXTH),
            (-1.0, 1.0),
            (1.0, 1.0),
        ],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(cover: &[u8]) -> f32 {
        cover.iter().map(|&c| f32::from(c) / 255.0).sum()
    }

    #[test]
    fn a_suit_covers_about_the_share_of_its_box_it_should() {
        for suit in Suit::ALL {
            let cover = Shape::suit(suit).cover(40, 20.0, 20.0, 36.0);
            let share = total(&cover) / (36.0 * 36.0);
            assert!((0.3..0.85).contains(&share), "{suit:?} covers {share}");
        }
    }

    #[test]
    fn a_suit_is_solid_in_the_middle_and_empty_in_the_corners_of_its_box() {
        for suit in Suit::ALL {
            let cover = Shape::suit(suit).cover(40, 20.0, 20.0, 36.0);
            assert_eq!(cover[39 * 40 + 39], 0, "{suit:?}");
            assert_eq!(cover[0], 0);
        }
        let heart = Shape::suit(Suit::Hearts).cover(40, 20.0, 20.0, 36.0);
        assert_eq!(heart[18 * 40 + 20], 255);
        let diamond = Shape::suit(Suit::Diamonds).cover(40, 20.0, 20.0, 36.0);
        assert_eq!(diamond[20 * 40 + 20], 255);
    }

    #[test]
    fn the_crescent_is_a_circle_less_a_bite() {
        let moon = total(&Shape::crescent().cover(40, 20.0, 20.0, 36.0));
        let disc = std::f32::consts::PI * (0.38_f32 * 36.0).powi(2);
        assert!(moon > disc * 0.3 && moon < disc * 0.9, "{moon} of {disc}");
    }

    #[test]
    fn a_shape_moved_by_a_part_of_a_pixel_changes_the_edge_and_not_the_area() {
        let one = total(&Shape::suit(Suit::Spades).cover(40, 20.0, 20.0, 30.0));
        let two = total(&Shape::suit(Suit::Spades).cover(40, 20.5, 20.25, 30.0));
        assert!((one - two).abs() < 4.0, "{one} against {two}");
    }

    #[test]
    fn the_pips_stand_in_the_places_of_a_playing_card() {
        for rank in 2..=10 {
            assert_eq!(pips(rank).len(), usize::from(rank));
        }
        assert!(pips(1).is_empty() && pips(11).is_empty());
        assert!(pips(5).contains(&(0.0, 0.5)));
    }

    #[test]
    fn painting_puts_the_color_where_the_shape_is() {
        let rect = Rect::new(0, 0, 30, 30);
        let mut bytes = vec![0; Canvas::bytes_of(&rect)];
        Shape::suit(Suit::Hearts).paint(
            &mut Canvas::over(rect, &mut bytes),
            15.0,
            15.0,
            20.0,
            Colour::rgb(0xff_0000),
        );
        let middle = (15 * 30 + 15) * 4;
        assert_eq!(&bytes[middle..middle + 4], &[0, 0, 255, 255]);
        assert_eq!(&bytes[..4], &[0, 0, 0, 0]);
    }
}
