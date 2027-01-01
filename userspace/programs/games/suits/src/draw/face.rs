// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A card's face and its back, drawn in a box as wide as the card. Every
//! length is a share of the width, so a card looks the same at each size.

use std::f64::consts::{PI, TAU};

use dukui::layout::{Circle, Line, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, StrokeStyle, Transform};
use dukui::style::{Color, Gradient};
use dukui::{BRAND_FAMILY, CanvasCx, TextStyle, Weight};

use super::deck::{card_height, card_shape};
use super::look::{self, Look};
use super::shapes::{self, Drawing};
use crate::preferences::Back;
use crate::rules::{ACE, Suit};

/// The box a figure is drawn in, in its own units.
const PANE: Size = Size::new(84.0, 98.0);
/// How far a figure's middle line slants from its middle to its side.
const SLANT: f64 = 0.06;
/// How far from the card's edge its back begins.
const FRAME: f64 = 0.055;

/// Where the marks of a card of two to ten are: across, from -1 to 1, and
/// down, from 0 to 1. The lower half stands on its head.
fn pips(rank: u8) -> &'static [(f64, f64)] {
    const THIRD: f64 = 1.0 / 3.0;
    match rank {
        2 => &[(0., 0.), (0., 1.)],
        3 => &[(0., 0.), (0., 0.5), (0., 1.)],
        4 => &[(-1., 0.), (1., 0.), (-1., 1.), (1., 1.)],
        5 => &[(-1., 0.), (1., 0.), (0., 0.5), (-1., 1.), (1., 1.)],
        6 => &[(-1., 0.), (1., 0.), (-1., 0.5), (1., 0.5), (-1., 1.), (1., 1.)],
        7 => &[(-1., 0.), (1., 0.), (0., 0.25), (-1., 0.5), (1., 0.5), (-1., 1.), (1., 1.)],
        8 => &[
            (-1., 0.),
            (1., 0.),
            (0., 0.25),
            (-1., 0.5),
            (1., 0.5),
            (0., 0.75),
            (-1., 1.),
            (1., 1.),
        ],
        9 => &[
            (-1., 0.),
            (1., 0.),
            (-1., THIRD),
            (1., THIRD),
            (0., 0.5),
            (-1., 1. - THIRD),
            (1., 1. - THIRD),
            (-1., 1.),
            (1., 1.),
        ],
        10 => &[
            (-1., 0.),
            (1., 0.),
            (0., THIRD / 2.),
            (-1., THIRD),
            (1., THIRD),
            (-1., 1. - THIRD),
            (1., 1. - THIRD),
            (0., 1. - THIRD / 2.),
            (-1., 1.),
            (1., 1.),
        ],
        _ => &[],
    }
}

/// What a card's corner calls its rank.
pub(crate) fn letter(rank: u8) -> String {
    match rank {
        ACE => "A".to_owned(),
        11 => "J".to_owned(),
        12 => "Q".to_owned(),
        13 => "K".to_owned(),
        rank => rank.to_string(),
    }
}

/// Draws the face of `suit` and `rank` on a card `w` wide, in `four` colors
/// of suits or in two.
pub(crate) fn face(
    painter: &mut Painter<'_>,
    cx: &CanvasCx<'_, '_>,
    w: f64,
    (suit, rank): (Suit, u8),
    (look, four): (Look, bool),
) {
    let (h, paper) = (card_height(w), look::paper());
    let ink = look.ink(suit, four);
    let card = card_shape(Point::default(), w);
    if look == Look::Contrast {
        painter.fill(&card, Color::rgb8(255, 255, 255));
        painter.stroke(&card, Color::rgb8(0, 0, 0), &StrokeStyle::new(2.0));
    } else {
        let [lit, plain, shaded] = paper.faces;
        let stops = [(0.0, lit), (0.5, plain), (1.0, shaded)];
        painter.fill(&card, Gradient::linear(Point::default(), Point::new(w * 0.4, h), stops));
        painter.stroke(&card, paper.edge, &StrokeStyle::new(0.9));
    }

    let size = (w * 0.29) as f32;
    let style = TextStyle::display().font(BRAND_FAMILY).weight(Weight::Semibold).size(size);
    let words = cx.layout_text(&letter(rank), &style, None);
    // The two figures of a ten are set closer, so that they clear the mark.
    let (left, squeezed) = if rank == 10 { (w * 0.055, 0.8) } else { (w * 0.065, 1.0) };
    let place = Transform::new(squeezed, 0.0, 0.0, 1.0, left, w * 0.295 - words.baseline());
    painter.transform(place, |painter| cx.draw_text(painter, &words, Point::default(), ink));
    mark(painter, suit, Point::new(w * 0.815, w * 0.185), w * 0.235, false, ink);

    if let Some(drawing) = shapes::figure(rank) {
        let pane = Size::new(w * 0.84, h - w * 0.44);
        let middle = Point::new(w / 2.0, w * 0.37 + pane.height / 2.0);
        figure(painter, drawing, suit, middle, pane.width / PANE.width);
        return;
    }
    let (top, bottom) = (w * 0.52, h - w * 0.20);
    if rank == ACE {
        let middle = Point::new(w / 2.0, (top + bottom) / 2.0 - w * 0.02);
        let line = StrokeStyle::new((w * 0.012).max(0.7));
        let sun = if look == Look::Contrast { ink } else { paper.sun.with_alpha(0.8) };
        painter.stroke(&Circle::new(middle, w * 0.335), sun, &line);
        for ray in 0..12 {
            let (sin, cos) = (TAU * f64::from(ray) / 12.0).sin_cos();
            let at = |far: f64| Point::new(middle.x + cos * w * far, middle.y + sin * w * far);
            painter.stroke(&Line::new(at(0.34), at(0.40)), sun, &line);
        }
        mark(painter, suit, middle, w * 0.46, false, ink);
        return;
    }
    let size = w * if rank > 8 { 0.20 } else { 0.225 };
    for (across, down) in pips(rank) {
        let at = Point::new(w / 2.0 + across * w * 0.235, top + down * (bottom - top));
        mark(painter, suit, at, size, *down > 0.5, ink);
    }
}

/// Draws the mark of `suit` around `at`, `size` tall, on its head when
/// `turned`.
pub(crate) fn mark(
    painter: &mut Painter<'_>,
    suit: Suit,
    at: Point,
    size: f64,
    turned: bool,
    ink: Color,
) {
    let scale = if turned { -size / 100.0 } else { size / 100.0 };
    let place = Transform::new(scale, 0.0, 0.0, scale, at.x, at.y);
    let dress = look::figure(suit);
    painter.transform(place, |painter| shapes::mark(suit).draw(painter, ink, dress, 0.0));
}

/// Draws a figure around `middle`, `unit` pixels to its unit: its upper
/// half, and the same turned round below the line across the middle.
fn figure(painter: &mut Painter<'_>, drawing: &Drawing, suit: Suit, middle: Point, unit: f64) {
    let dress = look::figure(suit);
    let [_, lining, gold, ..] = *dress;
    let (right, bottom) = (PANE.width / 2.0, PANE.height / 2.0);
    let slant = PANE.height * SLANT;
    let bounds = Rect::new(Point::new(-right, -bottom), PANE);
    let pane = RoundedRect::new(bounds, 4.0);
    let mut upper = Path::new();
    upper.move_to(Point::new(-right, -bottom));
    upper.line_to(Point::new(right, -bottom));
    upper.line_to(Point::new(right, -slant));
    upper.line_to(Point::new(-right, slant));
    upper.close();
    // A line of 0.6 pixels is the thinnest that still reads as a lead.
    let thinnest = 0.6 / unit;
    let place = Transform::scale(unit).then(&Transform::translate(Vector::new(middle.x, middle.y)));
    painter.transform(place, |painter| {
        painter.clip(&pane, |painter| {
            painter.fill(&bounds, Color::mix(lining, Color::rgb8(255, 255, 255), 0.62));
            for turn in [0.0, PI] {
                painter.transform(Transform::rotate(turn), |painter| {
                    painter.clip(&upper, |painter| drawing.draw(painter, lining, dress, thinnest));
                });
            }
            let band = Line::new(Point::new(right, -slant), Point::new(-right, slant));
            painter.stroke(&band, gold, &StrokeStyle::new((1.2 / unit).max(2.4)));
        });
        painter.stroke(&pane, gold, &StrokeStyle::new((1.0 / unit).max(1.8)));
    });
}

/// Draws the back `back` on a card `w` wide.
pub(crate) fn back(painter: &mut Painter<'_>, w: f64, back: Back, look: Look) {
    let h = card_height(w);
    let card = card_shape(Point::default(), w);
    if look == Look::Contrast {
        let (black, white) = (Color::rgb8(0, 0, 0), Color::rgb8(255, 255, 255));
        painter.fill(&card, black);
        let line = StrokeStyle::new(2.0);
        painter.clip(&card, |painter| {
            // Slanted lines nine pixels apart, whatever the card's size.
            let mut from = -h;
            while from < w {
                let slanted = Line::new(Point::new(from, h), Point::new(from + h, 0.0));
                painter.stroke(&slanted, white, &line);
                from += 9.0;
            }
        });
        painter.stroke(&card_shape(Point::new(1.0, 1.0), w - 2.0), white, &line);
        return;
    }
    let [lit, shaded, circles, gold] = *look::back(back);
    painter.fill(&card, look::paper().faces[1]);
    let frame = w * FRAME;
    let inner = Rect::new(Point::new(frame, frame), Size::new(w - 2.0 * frame, h - 2.0 * frame));
    let inner = RoundedRect::new(inner, w * 0.0525);
    let middle = Point::new(w / 2.0, h / 2.0);
    painter.clip(&inner, |painter| {
        let light =
            Gradient::linear(Point::default(), Point::new(w, h), [(0.0, lit), (1.0, shaded)]);
        painter.fill(&inner, light);
        let line = StrokeStyle::new((w * 0.011).max(0.6));
        let mut rosette = |middle: Point, size: f64| {
            for petal in 0..12 {
                let (sin, cos) = (TAU * f64::from(petal) / 12.0).sin_cos();
                let at = Point::new(middle.x + cos * size / 2.0, middle.y + sin * size / 2.0);
                painter.stroke(&Circle::new(at, size / 2.0), circles.with_alpha(0.42), &line);
            }
        };
        rosette(middle, w * 0.36);
        for corner in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)] {
            rosette(Point::new(corner.0, corner.1), w * 0.34);
        }
        painter.fill(&Circle::new(middle, w * 0.085), gold);
        painter.fill(&Circle::new(middle, w * 0.05), shaded);
    });
    painter.stroke(&inner, gold, &StrokeStyle::new((w * 0.013).max(0.7)));
    painter.stroke(&card, look::paper().edge, &StrokeStyle::new(0.9));
}
