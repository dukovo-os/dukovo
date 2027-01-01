// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cloth on the table and what shows where a pile is empty.

use std::sync::LazyLock;

use dukui::image::{Alpha, Image};
use dukui::layout::{Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::deck::{card_height, card_shape};
use super::face::mark;
use super::look::Look;
use crate::preferences::Cloth;
use crate::rules::Suit;

/// The side of the piece of weave that is laid beside itself, in logical
/// pixels: a multiple of the weave's six.
const PIECE: u16 = 384;

/// The weave alone: threads that lie over and under one another.
static WEAVE: LazyLock<Image> = LazyLock::new(|| {
    let mut pixels = Vec::with_capacity(usize::from(PIECE) * usize::from(PIECE) * 4);
    for y in 0..PIECE {
        for x in 0..PIECE {
            let over = (x / 3 + y / 3) % 2 == 0;
            // White at 4.5 hundredths on what lies over, and black at 7
            // along the upper edge of what lies under.
            let pixel = match (over, y % 3) {
                (true, _) => [255, 255, 255, 11],
                (false, 0) => [0, 0, 0, 18],
                (false, _) => [0; 4],
            };
            pixels.extend_from_slice(&pixel);
        }
    }
    Image::new(PIECE, PIECE, pixels, Alpha::Straight).expect("the pixels fill the piece")
});

/// Lays `cloth` over a table of `size`, lit from above its middle.
pub(crate) fn cloth(painter: &mut Painter<'_>, size: Size, cloth: Cloth, look: Look) {
    let table = Rect::new(Point::default(), size);
    let [lit, shaded] = look.cloth(cloth);
    painter.fill(&table, lit);
    if look == Look::Contrast {
        return;
    }
    let side = f64::from(PIECE);
    let mut y = 0.0;
    while y < size.height {
        let mut x = 0.0;
        while x < size.width {
            painter.image(&WEAVE, Rect::new(Point::new(x, y), Size::new(side, side)));
            x += side;
        }
        y += side;
    }
    let lamp = Point::new(size.width / 2.0, size.height * 0.34);
    let stops = [
        (0.0, Color::rgb8(255, 255, 255).with_alpha(0.13)),
        (0.45, shaded.with_alpha(0.12)),
        (1.0, shaded.with_alpha(0.92)),
    ];
    painter.fill(&table, Gradient::radial(lamp, size.width * 0.72, stops));
}

/// What an empty place shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mark {
    Nothing,
    Suit(Suit),
    /// The turn that lays the waste back on the stock.
    Turn,
}

/// Draws an empty place for a card `width` wide at `at`.
pub(crate) fn empty_place(
    painter: &mut Painter<'_>,
    at: Point,
    width: f64,
    shows: Mark,
    look: Look,
) {
    let (shape, ink) = (card_shape(at, width), look.spot());
    let (line, dashes, faint) = match look {
        Look::Contrast => (ink, [5.0, 4.0], 1.0),
        Look::Night => (ink.with_alpha(0.42), [5.0, 4.0], 0.26),
        Look::Day => (ink.with_alpha(0.55), [5.0, 4.0], 0.34),
    };
    if look != Look::Contrast {
        let shade = if look == Look::Night { 0.16 } else { 0.05 };
        painter.fill(&shape, Color::rgb8(0, 0, 0).with_alpha(shade));
    }
    let place = Rect::new(at, Size::new(width, card_height(width)));
    // The line stays inside, so that a card on the place hides all of it.
    let inside = RoundedRect::new(place.inset(1.2), width * 0.075 - 1.2);
    painter.stroke(&inside, line, &StrokeStyle::new(1.4).dashes(&dashes));
    let middle = Point::new(at.x + width / 2.0, at.y + card_height(width) / 2.0);
    match shows {
        Mark::Nothing => {}
        Mark::Suit(suit) => {
            mark(painter, suit, middle, width * 0.42, false, ink.with_alpha(faint));
        }
        Mark::Turn => turn(painter, middle, width * 0.2, ink.with_alpha(0.62)),
    }
}

/// Draws an arrow that goes round `middle`: the turned cards become the stock
/// again.
fn turn(painter: &mut Painter<'_>, middle: Point, radius: f64, ink: Color) {
    let at = |turn: f64, far: f64| {
        let (sin, cos) = (std::f64::consts::TAU * turn).sin_cos();
        Point::new(middle.x + cos * far, middle.y + sin * far)
    };
    let line = StrokeStyle::new((radius * 0.17).max(1.5));
    let mut arrow = Path::new();
    arrow.move_to(at(0.02, radius));
    arrow.arc_to(Vector::new(radius, radius), 0.0, true, true, at(0.86, radius));
    painter.stroke(&arrow, ink, &line);
    let mut head = Path::new();
    head.move_to(at(0.77, radius * 1.05));
    head.line_to(at(0.875, radius));
    head.line_to(at(0.84, radius * 0.52));
    painter.stroke(&head, ink, &line);
}
