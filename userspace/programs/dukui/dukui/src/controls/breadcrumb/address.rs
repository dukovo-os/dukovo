// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an address bar looks: a field on the glass of the window's frame, an
//! arrow behind each place, and the plate that a place lights up on.

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use crate::controls::look::from_start;
use crate::render::Painter;
use crate::style::Scheme;
use crate::widget::PaintCx;
use crate::window_tree::env::Direction;

/// The room between the ends of the field and what is in it, the size of the
/// icon in front, and the width of what holds an arrow.
pub(super) const EDGE: f64 = 7.0;
pub(super) const ICON: f64 = 14.0;
pub(super) const ARROW: f64 = 15.0;

/// Where the first place begins, behind the icon and its arrow.
pub(super) const BEFORE: f64 = EDGE + ICON + ARROW;

/// How much higher a place is than a row of words, for its plate.
pub(super) const TALLER: f64 = 1.0;

/// How round the corners of the field and of a plate are.
const CORNER: f64 = 2.0;

/// Draws the field in `rect`. The frame's glass shows through it a little,
/// so the names are read over any picture behind the window; in high
/// contrast, and with less transparency, it is solid.
pub(super) fn ground(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let (fill, border) = match cx.scheme() {
        Scheme::Dark => {
            (Color::rgb8(4, 12, 24).with_alpha(0.72), Color::rgb8(150, 195, 255).with_alpha(0.38))
        }
        Scheme::Light => {
            (Color::rgb8(255, 255, 255).with_alpha(0.88), Color::rgb8(20, 40, 70).with_alpha(0.55))
        }
        _ => (cx.color(Token::Background), cx.color(Token::Text)),
    };
    let fill = if cx.reduce_transparency() { cx.color(Token::Background) } else { fill };
    painter.fill(&RoundedRect::new(rect, CORNER), fill);
    if cx.scheme() == Scheme::Dark {
        let inside = rect.inset(1.0);
        let shade = Rect::new(inside.origin, Size::new(inside.width(), 1.0));
        painter.fill(&shade, Color::rgb8(0, 0, 0).with_alpha(0.35));
    }
    edge(painter, rect, border);
}

/// Draws the arrow behind a place, in the room of [`ARROW`] that begins
/// `start` from the start edge of `bounds`.
pub(super) fn arrow(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, start: f64) {
    const SIZE: Size = Size::new(5.0, 7.0);
    let direction = cx.direction();
    let left = from_start(bounds, direction, start + (ARROW - SIZE.width) / 2.0, SIZE.width);
    let (near, far) = match direction {
        Direction::LeftToRight => (left, left + SIZE.width),
        Direction::RightToLeft => (left + SIZE.width, left),
    };
    let middle = bounds.center().y;
    let mut arrow = Path::new();
    arrow.move_to(Point::new(near, middle - SIZE.height / 2.0));
    arrow.line_to(Point::new(far, middle));
    arrow.line_to(Point::new(near, middle + SIZE.height / 2.0));
    arrow.close();
    painter.fill(&arrow, cx.color(Token::Muted));
}

/// Draws the plate of a place under the pointer.
pub(super) fn plate(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, is_pressed: bool) {
    let strength = if is_pressed { 0.5 } else { 0.3 };
    let (fill, line) = match cx.scheme() {
        Scheme::Dark => (Color::rgb8(110, 175, 240), Color::rgb8(150, 200, 255)),
        Scheme::Light => (Color::rgb8(70, 130, 200), Color::rgb8(40, 90, 160)),
        _ => return edge(painter, rect, cx.color(Token::Accent)),
    };
    painter.fill(&RoundedRect::new(rect, CORNER), fill.with_alpha(strength));
    edge(painter, rect, line.with_alpha(0.6));
}

fn edge(painter: &mut Painter<'_>, rect: Rect, color: Color) {
    let line = RoundedRect::new(rect.inset(0.5), CORNER - 0.5);
    painter.stroke(&line, color, &StrokeStyle::new(1.0));
}
