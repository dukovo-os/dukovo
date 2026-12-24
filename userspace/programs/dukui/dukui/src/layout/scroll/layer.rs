// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a scroll and a list share in drawing into a scroll layer
//! (section 35.4): the scroll bar's thumb as a layer that follows the
//! scroll, and the device pixels a layer and its rows are counted in.

use std::sync::Arc;

use dukui_render::geometry::Transform;
use dukui_render::layer::Track;
use dukui_render::scene::Scene;

use crate::layout::{Point, Rect, Size, Vector};
use crate::render::{Follower, Follows, Painter};
use crate::widget::PaintCx;

use super::{Bar, paint_thumb};

/// `length` device pixels as a layer's side, whole and within a `u16`.
pub(crate) fn pixels(length: f64) -> u16 {
    // A float's cast saturates, so a side past the renderer's limit is the
    // limit.
    length.ceil().max(0.0) as u16
}

/// `length` device pixels as rows of a scroll layer's content.
pub(crate) fn rows(length: f64) -> u32 {
    length.round().max(0.0) as u32
}

/// The layer of `bar`'s thumb, which the render thread moves along the
/// track as the scroll moves.
pub(crate) fn thumb_layer(cx: &PaintCx<'_>, bar: &Bar) -> Follower {
    let scale = cx.scale();
    let track = bar.track(cx.bounds(), cx.direction());
    let thumb = bar.thumb_rect(track, cx.direction());
    let mut scene = Scene::new(scale);
    {
        let size = thumb.size;
        let mut layer = Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), size));
        paint_thumb(cx, &mut layer, Rect::new(Point::new(0.0, 0.0), size), true);
    }
    // The thumb travels the track less its inset at each end.
    let inset = thumb.left() - track.left();
    let travel = Track {
        start: (track.top() + inset) * scale,
        length: (track.height() - 2.0 * inset) * scale,
    };
    Follower {
        scene: Arc::new(scene),
        size: (pixels(thumb.width() * scale), pixels(thumb.height() * scale)),
        x: thumb.left() * scale,
        follows: Follows::Thumb(travel),
    }
}

/// Records what `paint` draws in the window's places into a scene whose
/// first row is the content's row `top`, `height` logical pixels of it,
/// from a scroll at `offset` whose widget is at `bounds`.
pub(crate) fn record(
    scale: f64,
    bounds: Rect,
    offset: f64,
    (top, height): (f64, f64),
    paint: impl FnOnce(&mut Painter<'_>),
) -> Scene {
    let mut content = Scene::new(scale);
    {
        let visible = Rect::new(Point::new(0.0, 0.0), Size::new(bounds.width(), height));
        let mut layer = Painter::new(&mut content, visible);
        // From the window's place at the scroll the UI thread knows to the
        // content's, from the first row recorded.
        let shift = Vector::new(-bounds.left(), offset - top - bounds.top());
        layer.transform(Transform::translate(shift), paint);
    }
    content
}
