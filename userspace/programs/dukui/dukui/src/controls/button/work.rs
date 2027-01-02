// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `button(..).progress(..)`: work a button started, shown in the button
//! (section 12).
//!
//! How far the work is shows as a thin fill along the bottom edge, and
//! work of unknown length as a turning ring, which stands still for a person
//! who reduces motion. The screen reader hears it in the button's name, and hears of the end once,
//! unless the person stopped the work. When a press does not stop it, see
//! whether the button has `.on_stop` and what `command_state` says of it.

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_tokens::Token;

use super::super::look::{from_start, in_the_middle};
use super::super::progress::paint_ring;
use super::{ButtonKind, PADDING};
use crate::format;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::PaintCx;

/// How wide and tall the ring is, as `progress::ring()` draws it.
pub(super) const RING: f64 = 16.0;

/// The side of the stop sign.
const STOP: f64 = 8.0;

/// Room between the words and the ring or the stop sign.
const GAP: f64 = 6.0;

/// How high the fill along the bottom edge is.
const FILL: f64 = 3.0;

/// How far work is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Work {
    /// From 0 to 1.
    Done(f64),
    Unknown,
}

impl Work {
    pub(super) fn new(fraction: Option<f64>) -> Work {
        match fraction {
            Some(fraction) if fraction.is_nan() => Work::Done(0.0),
            Some(fraction) => Work::Done(fraction.clamp(0.0, 1.0)),
            None => Work::Unknown,
        }
    }

    pub(super) fn is_known(self) -> bool {
        matches!(self, Work::Done(_))
    }

    pub(super) fn is_done(self) -> bool {
        matches!(self, Work::Done(fraction) if fraction >= 1.0)
    }

    /// The name the screen reader reads: "Install, 40%. Press to stop".
    pub(super) fn spoken(self, label: Text, stops: bool) -> Text {
        let id = match (self, stops) {
            (Work::Done(_), true) => "dukui-button-progress-stop",
            (Work::Done(_), false) => "dukui-button-progress",
            (Work::Unknown, true) => "dukui-button-working-stop",
            (Work::Unknown, false) => "dukui-button-working",
        };
        let words = Text::message(id).arg("label", label);
        match self {
            Work::Done(fraction) => words.arg("percent", format::percent(fraction)),
            Work::Unknown => words,
        }
    }
}

/// The room the ring takes before the words and the stop sign after them.
/// The ring of an icon-only button stands where its icon does.
pub(super) fn room(kind: &ButtonKind) -> (f64, f64) {
    let ring = kind.work == Some(Work::Unknown) && !kind.icon_only;
    let lead = if ring { RING + GAP } else { 0.0 };
    let trail = if kind.stops().is_some() { STOP + GAP } else { 0.0 };
    (lead, trail)
}

/// Draws how far the work is, along the bottom edge from the start.
pub(super) fn paint_fill(
    kind: &ButtonKind,
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
) {
    let Some(Work::Done(fraction)) = kind.work else { return };
    let width = (bounds.width() * fraction).round();
    if width <= 0.0 {
        return;
    }
    let left = from_start(bounds, cx.direction(), 0.0, width);
    let fill = Rect::new(Point::new(left, bounds.bottom() - FILL), Size::new(width, FILL));
    let outline = RoundedRect::new(bounds, cx.token_size("corner.button"));
    painter.clip(&outline, |painter| painter.fill(&fill, cx.color(Token::Accent)));
}

/// Draws the stop sign before the end edge, in the color of the words.
pub(super) fn paint_stop(
    kind: &ButtonKind,
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    ink: Color,
) {
    if kind.stops().is_none() {
        return;
    }
    let start = bounds.width() - PADDING - STOP;
    let left = from_start(bounds, cx.direction(), start, STOP);
    let top = bounds.top() + ((bounds.height() - STOP) / 2.0).round();
    let sign = Rect::new(Point::new(left, top), Size::new(STOP, STOP));
    painter.fill(&RoundedRect::new(sign, 1.0), ink);
}

/// Draws the ring in the middle of `room`, `turned` that part of a turn on.
pub(super) fn paint_ring_in(cx: &PaintCx<'_>, painter: &mut Painter<'_>, room: Rect, turned: f64) {
    paint_ring(cx, painter, in_the_middle(room, RING), turned);
}

/// Draws the ring of a button that shows content of its own.
pub(super) fn paint_ring_at_start(
    kind: &ButtonKind,
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    turned: f64,
) {
    if room(kind).0 > 0.0 {
        let left = from_start(bounds, cx.direction(), PADDING, RING);
        let place = Rect::new(Point::new(left, bounds.top()), Size::new(RING, bounds.height()));
        paint_ring_in(cx, painter, place, turned);
    }
}

#[cfg(test)]
mod tests;
