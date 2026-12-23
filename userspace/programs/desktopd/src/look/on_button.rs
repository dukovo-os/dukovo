// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app's button on the taskbar shows beside its icon: the fill of
//! its progress and the ground of its badge.

use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Scheme, Token};
use dukui::widget::PaintCx;
use window_protocols::shell::{Progress, WHOLE};

use super::white;

/// How high the fill of a button's progress is, and how far it lies from the
/// button's sides and bottom.
const PROGRESS: (f64, f64, f64) = (4.0, 3.0, 5.0);

/// How much of the button the moving part of a busy one covers.
const BUSY: f64 = 0.35;

/// The fill of a button's progress along its lower part, from the start
/// edge: green, amber while paused, red once failed, and a part that moves
/// while it is only known to be busy.
pub(super) fn bar(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    (kind, share): (Progress, u32),
    phase: f32,
    right_to_left: bool,
) {
    let (height, side, below) = PROGRESS;
    let whole = bounds.width() - 2.0 * side;
    let (from, width) = match kind {
        Progress::None => return,
        Progress::Busy => (f64::from(phase) * (1.0 - BUSY) * whole, BUSY * whole),
        _ => (0.0, whole * f64::from(share.min(WHOLE)) / f64::from(WHOLE)),
    };
    let left = if right_to_left {
        bounds.right() - side - from - width
    } else {
        bounds.left() + side + from
    };
    let top = bounds.bottom() - below - height;
    let fill = Rect::new(Point::new(left, top), Size::new(width, height));
    let color = match kind {
        _ if cx.scheme() == Scheme::HighContrast => cx.color(Token::Text),
        Progress::Paused => Color::hex("#f0c43a"),
        Progress::Failed => Color::hex("#e5584a"),
        _ => Color::hex("#3cc23f"),
    };
    painter.fill(&RoundedRect::new(fill, 2.0), color);
}

/// The round ground of a badge.
pub(super) fn badge(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    let round = bounds.height() / 2.0;
    let shape = RoundedRect::new(bounds, round);
    let edge = RoundedRect::new(bounds.inset(0.5), round - 0.5);
    let line = StrokeStyle::new(1.0);
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&shape, cx.color(Token::Background));
        painter.stroke(&edge, cx.color(Token::Text), &line);
        return;
    }
    painter.fill(&shape, Color::hex("#d8432e"));
    painter.stroke(&edge, white(0.7), &line);
}
