// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app's button on the taskbar shows beside its icon: the fill of
//! its progress and the ground of its badge.

use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{Direction, PaintCx};
use window_protocols::shell::{Progress, WHOLE};

use super::{down, white};

/// How much of the button the moving part of a busy one covers.
const BUSY: f64 = 0.35;

/// How high a fill is in high contrast, and how far it lies from the
/// button's sides and bottom.
const PLAIN: f64 = 3.0;

/// What a button is filled in, from its top to its bottom.
type Fill = [Color; 2];

/// Fills the button at `bounds` for the progress `share` of the kind `kind`
/// from its start edge: green, amber while paused, red once failed, and a
/// part that moves while it is only known to be busy.
pub(super) fn progress(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    (kind, share): (Progress, u32),
    phase: f32,
) {
    let part = match kind {
        Progress::None => return,
        Progress::Busy => (f64::from(phase) * (1.0 - BUSY), BUSY),
        _ => (0.0, f64::from(share.min(WHOLE)) / f64::from(WHOLE)),
    };
    let colors = match kind {
        Progress::Paused => [(255, 214, 110), (225, 160, 30)],
        Progress::Failed => [(255, 130, 115), (200, 50, 40)],
        _ => [(120, 235, 120), (40, 170, 50)],
    };
    let [top, bottom] = colors.map(|(red, green, blue)| Color::rgb8(red, green, blue));
    filled(cx, painter, bounds, part, [top.with_alpha(0.55), bottom.with_alpha(0.45)]);
}

/// Fills the button at `bounds` as far as its app has started.
pub(super) fn starting(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, share: f32) {
    let share = (f64::from(share.clamp(0.0, 1.0)) * f64::from(WHOLE)) as u32;
    progress(cx, painter, bounds, (Progress::Normal, share), 0.0);
}

/// Fills the part of the button at `bounds` that starts at `from` of its
/// width and is `share` of it wide: all its height in `fill`, or a plain bar
/// at its foot in high contrast.
fn filled(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    (from, share): (f64, f64),
    fill: Fill,
) {
    let plain = cx.scheme() == Scheme::HighContrast;
    let around = if plain { bounds.inset(PLAIN) } else { bounds };
    let (from, width) = (from * around.width(), share * around.width());
    let left = match cx.direction() {
        Direction::LeftToRight => around.left() + from,
        Direction::RightToLeft => around.right() - from - width,
    };
    let height = if plain { PLAIN } else { around.height() };
    let place = Rect::new(Point::new(left, around.bottom() - height), Size::new(width, height));
    if plain {
        painter.fill(&place, cx.color(Token::Text));
    } else {
        painter.fill(&place, down(&place, [(0.0, fill[0]), (1.0, fill[1])]));
    }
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
