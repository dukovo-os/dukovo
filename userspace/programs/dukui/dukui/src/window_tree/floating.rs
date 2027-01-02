// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shadow of what floats over a window: a menu, a popover, a list, a
//! tip (section 20.2 of the design).
//!
//! Whoever draws the ground of such a surface draws its shadow first
//! ([`paint_shadow`]), or has it by `.shadow(Elevation::Floating)`. The
//! surface is made larger than its content by [`shadow_room`], so that no
//! edge cuts the shadow off; the window server leaves that room out where it
//! places the surface and sends the pointer ([`Around`]). High contrast has
//! no shadow and so no room. When a shadow ends in a line, start at
//! [`shadow_room`].

use dukui_platform::Around;
use dukui_render::geometry::{Rect, RoundedRect, Shape as _};
use dukui_tokens::{Resolved, Value};

use super::paint::draw_shadow;
use crate::render::Painter;
use crate::style::Elevation;
use crate::widget::PaintCx;

/// How far a blur shows, as a part of it: two and a half of the deviations
/// it is two of. What a black shadow has beyond is under two steps of a
/// color's 255, and under a quarter of one with the built-in theme's.
const SHOWS: f64 = 1.25;

/// The step of the room, in points: at 125, 150 and 175 percent it is whole
/// pixels, so the content keeps the pixels it has with no room around it.
const STEP: f64 = 4.0;

/// The most room on one side, in points, which bounds the memory of a menu
/// whatever a theme's file says.
const MOST: f64 = 128.0;

/// Draws the shadow under a ground at `place` whose corners are rounded by
/// `radius`.
pub(crate) fn paint_shadow(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect, radius: f64) {
    let Some(token) = Elevation::Floating.token() else { return };
    let grown =
        |spread: f64| RoundedRect::new(place.outset(spread), (radius + spread).max(0.0)).to_path();
    draw_shadow(painter, grown, cx.inherited.tokens.get(token));
}

/// The room that the shadow needs around a surface drawn with `tokens`, in
/// points, where a logical pixel is `text_size` of them.
pub(crate) fn shadow_room(tokens: &Resolved, text_size: f64) -> Around {
    let value = Elevation::Floating.token().and_then(|token| tokens.get(token));
    let Some(Value::Shadow(layers)) = value else { return Around::default() };
    let side = |toward: fn(f64, f64) -> f64| {
        let most = layers.iter().map(|layer| {
            let shows = SHOWS * f64::from(layer.blur) + f64::from(layer.spread);
            shows + toward(f64::from(layer.across), f64::from(layer.down))
        });
        let points = most.fold(0.0, f64::max) * text_size;
        // Between nothing and the most, so the cast keeps it.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded")]
        let points = ((points / STEP).ceil() * STEP).min(MOST) as u32;
        points
    };
    Around {
        left: side(|across, _| -across),
        top: side(|_, down| -down),
        right: side(|across, _| across),
        bottom: side(|_, down| down),
    }
}
