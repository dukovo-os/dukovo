// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The signs of who a line is from, and the sides' colors. A sign is a small
//! square: filled at its left for the one side, at its right for the other,
//! whole for both, and a pen's stroke for what the person typed. It is the same
//! at a side's head, beside its lines and in the result, and is told without its
//! color.

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::stroke::{Cap, StrokeStyle};

use crate::controls::look::readable;
use crate::merging::{Origin, Side};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::PaintCx;

/// A side's color: its `"words"`, its `"edge"`, or with nothing the ground of
/// its lines.
pub(in crate::controls) fn side_color(cx: &PaintCx<'_>, side: Side, what: &str) -> Color {
    cx.color_named(match (side, what) {
        (Side::Other, "words") => "merge.other-words",
        (Side::Other, "edge") => "merge.other-edge",
        (Side::Other, _) => "merge.other",
        (_, "words") => "merge.one-words",
        (_, "edge") => "merge.one-edge",
        _ => "merge.one",
    })
}

/// Draws the sign of `origin` in `place`, which has the ground `on`.
pub(in crate::controls) fn paint_sign(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    place: Rect,
    origin: Origin,
    on: Color,
) {
    if origin == Origin::Typed {
        let mut pen = Path::new();
        pen.move_to(Point::new(place.left() + 1.5, place.bottom() - 1.5));
        pen.line_to(Point::new(place.right() - 2.0, place.top() + 2.0));
        let style = StrokeStyle::new(2.5).cap(Cap::Round);
        painter.stroke(&pen, readable(cx.color(Token::Muted), on), &style);
        return;
    }
    let [one, other] = [Side::One, Side::Other].map(|side| side_color(cx, side, "edge"));
    let half = (place.width() / 2.0).floor();
    let left = Rect::new(place.origin, Size::new(half, place.height()));
    let right = Point::new(place.left() + half, place.top());
    let right = Rect::new(right, Size::new(place.width() - half, place.height()));
    if origin != Origin::Other {
        painter.fill(&left, one);
    }
    if origin != Origin::One {
        painter.fill(&right, other);
    }
    let edge = if origin == Origin::Other { other } else { one };
    if origin != Origin::Both {
        painter.stroke(&place.inset(0.5), edge, &StrokeStyle::new(1.0));
    }
}
