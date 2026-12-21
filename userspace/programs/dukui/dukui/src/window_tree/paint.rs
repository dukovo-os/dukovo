// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Painting the window's tree into a scene: each node's widget, inside what
//! its modifiers draw around it.
//!
//! A node is drawn moved by its transform and at its opacity; its shadow
//! is under it, its content is cut to its clip, and its border is over it,
//! each following the clip's outline. A marker from the person's data is a
//! bar along its start edge, inside the clip. A node that does not fit its
//! place is clipped to it, and a debug build draws a hatched edge on it, so
//! the overflow is seen in development.

use std::cell::RefCell;

use dukui_render::color::Color;
use dukui_render::geometry::{Line, Path, Point, Rect, Shape, Size, Vector};
use dukui_render::painter::Shadow;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::{Resolved, Token, Value};

use super::env::{Direction, Env, Inherited};
use super::pass::overflow;
use crate::controls::look::data_color;
use crate::reconcile::Retained;
use crate::render::{Painter, ScrollLayer};
use crate::style::Outline;
use crate::widget::PaintCx;

/// The width of the debug build's hatched edge, and the distance between
/// its stripes.
const HATCH: f64 = 6.0;

/// How wide a marker's bar is, in logical pixels.
pub(crate) const MARKER: f64 = 3.0;

/// What one paint of the window reads.
pub(crate) struct PaintWalk<'e> {
    pub(crate) env: &'e Env,
    /// The serial of the node the focus ring is drawn around, while it
    /// shows.
    pub(crate) ring: Option<u64>,
    /// Where lists and scrolls put the layers they draw their content
    /// into, when the window's draw so (section 19.3).
    pub(crate) layers: Option<&'e RefCell<Vec<ScrollLayer>>>,
}

/// The focus ring's width and its gap from the element's edge, in logical
/// pixels, as the design spec draws it (`outline: 2px; outline-offset:
/// 2px`).
const RING: f64 = 2.0;
const RING_GAP: f64 = 2.0;

/// A token's color as the painter takes it.
pub(crate) fn color(color: dukui_tokens::Color) -> Color {
    Color::rgb8(color.red, color.green, color.blue).with_alpha(f32::from(color.alpha) / 255.0)
}

/// The color token `name` of `tokens`. Every color token of the spec has
/// a value in a resolved table; a name this crate got wrong draws nothing.
pub(crate) fn color_named(tokens: &Resolved, name: &str) -> Color {
    let found = tokens.color_named(name);
    debug_assert!(found.is_some(), "{name} is no color token");
    found.map_or(Color::rgb8(0, 0, 0).with_alpha(0.0), color)
}

/// The clip of `node`: its own, or its place when it does not fit it.
pub(crate) fn clip_of(node: &Retained) -> Option<Outline> {
    node.modifiers.clip.or(overflow(node).map(|_| Outline::Rect))
}

/// Paints `node`, which sits in a region that gives it `around`.
pub(crate) fn paint_node(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    match node.transform {
        Some(transform) => {
            painter.transform(transform, |painter| at_opacity(walk, node, painter, around));
        }
        None => at_opacity(walk, node, painter, around),
    }
}

fn at_opacity(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    match node.modifiers.opacity {
        Some(opacity) => {
            painter.opacity(opacity as f32, |painter| framed(walk, node, painter, around));
        }
        None => framed(walk, node, painter, around),
    }
}

/// Draws the shadow, the clipped content, the border and the overflow's
/// hatch of `node`.
fn framed(walk: &PaintWalk<'_>, node: &Retained, painter: &mut Painter<'_>, around: Inherited<'_>) {
    let modifiers = &node.modifiers;
    let inside = around.inside(walk.env, modifiers);
    let outline = modifiers.clip.unwrap_or_default().path(node.place, inside.tokens);
    if let Some(elevation) = modifiers.shadow {
        draw_shadow(painter, &outline, node.place, inside.tokens.get(elevation.token()));
    }
    if modifiers.glass {
        draw_glass(walk, painter, node.place, inside.tokens);
    }
    let content = |painter: &mut Painter<'_>| {
        match node.turn {
            Some(turn) => painter.transform(turn, |painter| widget(walk, node, painter, inside)),
            None => widget(walk, node, painter, inside),
        }
        if let Some(marker) = modifiers.marker {
            draw_marker(painter, node, marker.in_scheme(inside.tokens), inside.tokens);
        }
    };
    match clip_of(node) {
        Some(clip) => painter.clip(&clip.path(node.place, inside.tokens), content),
        None => content(painter),
    }
    if let Some(border) = modifiers.border {
        let (token, width) = border.line();
        let inset =
            modifiers.clip.unwrap_or_default().path(node.place.inset(width / 2.0), inside.tokens);
        painter.stroke(&inset, color_named(inside.tokens, token), &StrokeStyle::new(width));
    }
    if walk.ring == Some(node.serial) {
        // The ring follows the element's outline, grown by its gap and half
        // its width, so its inner edge stands RING_GAP off the element.
        let ring = node.place.outset(RING_GAP + RING / 2.0);
        let path = modifiers.clip.unwrap_or_default().path(ring, inside.tokens);
        painter.stroke(&path, color_named(inside.tokens, "focus"), &StrokeStyle::new(RING));
    }
    if cfg!(debug_assertions)
        && let Some(wanted) = overflow(node)
    {
        hatch(painter, node, wanted);
    }
}

fn widget(walk: &PaintWalk<'_>, node: &Retained, painter: &mut Painter<'_>, inside: Inherited<'_>) {
    let Some(widget) = &node.state else { return };
    let mut cx = PaintCx {
        walk,
        children: &node.children,
        bounds: node.content.snapped(walk.env.device_scale()),
        inherited: inside,
        ringed: walk.ring == Some(node.serial),
        serial: node.serial,
    };
    widget.paint(&mut cx, painter);
}

/// How much of the pane's color the ground of `.extend_glass()` has, so the
/// window's glass shows through.
const GLASS_ALPHA: f32 = 0.55;

/// Fills `place` with the pane's color: translucent over the window's
/// glass, solid when the person reduces transparency.
fn draw_glass(walk: &PaintWalk<'_>, painter: &mut Painter<'_>, place: Rect, tokens: &Resolved) {
    let pane = color_named(tokens, Token::Pane.name());
    let ground = if walk.env.reduce_transparency {
        pane.with_alpha(1.0)
    } else {
        pane.with_alpha(GLASS_ALPHA)
    };
    painter.fill(&place, ground);
}

/// Draws `node`'s marker, in `color` lightened or darkened as far as 3:1
/// with the ground needs, as a bar along the edge its lines start from.
fn draw_marker(painter: &mut Painter<'_>, node: &Retained, color: Color, tokens: &Resolved) {
    let place = node.place;
    let left = match node.laid.direction {
        Direction::LeftToRight => place.left(),
        Direction::RightToLeft => place.right() - MARKER,
    };
    let bar = Rect::new(Point::new(left, place.top()), Size::new(MARKER, place.height()));
    let ground = color_named(tokens, Token::Background.name());
    painter.fill(&bar, data_color(color, ground));
}

/// Draws each layer of the shadow token's value under `outline`.
fn draw_shadow(painter: &mut Painter<'_>, outline: &Path, place: Rect, value: Option<&Value>) {
    let Some(Value::Shadow(layers)) = value else { return };
    for layer in layers {
        let spread = f64::from(layer.spread);
        let shape = if spread == 0.0 { outline.clone() } else { place.outset(spread).to_path() };
        let offset = Vector::new(f64::from(layer.across), f64::from(layer.down));
        painter.shadow(&shape, &Shadow::new(offset, f64::from(layer.blur), color(layer.color)));
    }
}

/// Stripes along the end edges where `node`, which wanted `wanted`, does
/// not fit its place.
fn hatch(painter: &mut Painter<'_>, node: &Retained, wanted: Size) {
    let place = node.place;
    let has = node.laid.relative.size;
    let mut bands = Vec::new();
    if wanted.width > has.width {
        let left = match node.laid.direction {
            Direction::LeftToRight => place.right() - HATCH,
            Direction::RightToLeft => place.left(),
        };
        bands.push(Rect::new(Point::new(left, place.top()), Size::new(HATCH, place.height())));
    }
    if wanted.height > has.height {
        let top = place.bottom() - HATCH;
        bands.push(Rect::new(Point::new(place.left(), top), Size::new(place.width(), HATCH)));
    }
    let stripe = Color::rgb8(0xE0, 0x30, 0x30);
    for band in bands {
        painter.clip(&band, |painter| {
            let reach = band.width() + band.height();
            let mut along = -reach;
            while along < reach {
                let from = Point::new(band.left() + along, band.bottom());
                let to = Point::new(band.left() + along + band.height(), band.top());
                painter.stroke(&Line::new(from, to), stripe, &StrokeStyle::new(1.5));
                along += HATCH;
            }
        });
    }
}
