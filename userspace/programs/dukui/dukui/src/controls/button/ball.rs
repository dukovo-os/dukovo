// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ball of glass that Back and Forward are in the head of a window
//! (`button(command).ball()`), brighter under the pointer. In high contrast
//! it is a circle with a line.

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Point, Rect, RoundedRect};
use dukui_render::gradient::Gradient;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use crate::controls::look::{Face, paint_icon};
use crate::render::Painter;
use crate::widget::PaintCx;

/// How wide it is at the usual size of controls, and its icon.
pub(super) const SIDE: f64 = 26.0;
pub(super) const ICON: f64 = 14.0;

/// How much wider it is than a control is high.
pub(super) const WIDER: f64 = 2.0;

/// The strength of a ball that nothing can be done with.
const REFUSED: f32 = 0.45;

/// Draws the ball in `rect` with the icon `icon` at its place, on the face
/// `face`: none for one that is not available.
pub(super) fn paint(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    rect: Rect,
    face: Option<Face>,
    icon: Option<(&str, Rect)>,
) {
    match face {
        Some(face) => glass(cx, painter, rect, face),
        None => painter.opacity(REFUSED, |painter| glass(cx, painter, rect, Face::Rest)),
    }
    if let Some((icon, place)) = icon {
        paint_icon(cx, painter, bare(icon), place);
    }
    if cx.ringed() {
        let radius = rect.width() / 2.0 - 1.0;
        cx.focus_ring(painter, &RoundedRect::new(rect.inset(1.0), radius));
    }
}

/// The arrow alone, for the set's icons of the two commands, which are
/// balls themselves.
fn bare(icon: &str) -> &str {
    match icon {
        "go-previous" => "arrow-previous",
        "go-next" => "arrow-next",
        icon => icon,
    }
}

fn glass(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, face: Face) {
    let radius = rect.width() / 2.0;
    let shape = Circle::new(rect.center(), radius);
    let is_lit = matches!(face, Face::Hover | Face::Pressed);
    if cx.high_contrast() {
        let (ground, line) = if is_lit {
            (Token::Accent, Token::OnAccent)
        } else {
            (Token::Background, Token::Text)
        };
        painter.fill(&shape, cx.color(ground));
        return edge(painter, rect, radius, cx.color(line));
    }
    let white = |share: f32| Color::rgb8(255, 255, 255).with_alpha(share);
    let under = Point::new(rect.center().x, rect.top() + rect.height() * 0.8);
    let (bright, deep) = if is_lit { ("#8cceff", "#2f74c9") } else { ("#6fb7f2", "#1f5fb0") };
    let body = [(0.0, Color::hex(bright)), (1.0, Color::hex(deep))];
    painter.fill(&shape, Gradient::radial(under, rect.height() * 0.7, body));
    let above = Point::new(rect.center().x, rect.top() + rect.height() * 0.22);
    let shine = [(0.0, white(0.85)), (1.0, white(0.0))];
    painter.fill(&shape, Gradient::radial(above, rect.height() * 0.45, shine));
    if face == Face::Pressed {
        painter.fill(&shape, Color::rgb8(0, 0, 0).with_alpha(0.2));
    }
    edge(painter, rect.inset(1.0), radius - 1.0, white(0.4));
    edge(painter, rect, radius, Color::rgb8(10, 30, 60).with_alpha(0.7));
}

/// A line inside the circle of `radius` in `rect`.
fn edge(painter: &mut Painter<'_>, rect: Rect, radius: f64, color: Color) {
    let line = RoundedRect::new(rect.inset(0.5), radius - 0.5);
    painter.stroke(&line, color, &StrokeStyle::new(1.0));
}
