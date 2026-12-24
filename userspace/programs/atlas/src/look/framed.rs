// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small picture of what is in a file, like a print: with a thin white
//! edge, and a dark line around it that sets it off from a light ground.

use dukui::image::Image;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::StrokeStyle;

use super::{black, sized, white};

/// The smallest picture, in points, that has the dark line too: on a smaller
/// one it would take too much of what is to be seen.
const LINED: f64 = 32.0;
/// How round the corners are.
const CORNER: f64 = 1.0;

/// `picture` in the middle of the room of an icon of so many `points`, whole
/// and never larger than it is.
#[must_use]
pub fn framed<V: Commands>(picture: &Image, points: f64) -> Element<V> {
    let size = fitted(picture, points);
    let picture = picture.clone();
    let drawn = canvas::<V>(move |painter, cx| {
        let room = cx.size();
        let middle = |room: f64, size: f64| ((room - size) / 2.0).floor();
        let corner = Point::new(middle(room.width, size.width), middle(room.height, size.height));
        let mut rect = Rect::new(corner, size);
        if room.height > LINED {
            painter.fill(&RoundedRect::new(rect, CORNER + 1.0), black(0.45));
            rect = rect.inset(1.0);
        }
        painter.image(&picture, rect);
        painter.stroke(
            &RoundedRect::new(rect.inset(0.5), CORNER),
            white(0.8),
            &StrokeStyle::new(1.0),
        );
    });
    sized(drawn, points)
}

/// How large `picture` is drawn in a room of `points`: in whole points, so
/// that its edge is sharp.
fn fitted(picture: &Image, points: f64) -> Size {
    let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
    let share = (points / width.max(height)).min(1.0);
    // A strip is still to be seen, and its edge takes two points.
    let side = |side: f64| (side * share).round().clamp(4.0, points);
    Size::new(side(width), side(height))
}
