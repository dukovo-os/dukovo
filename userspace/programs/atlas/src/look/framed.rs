// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small picture of what is in a file, like a print: with a thin white
//! edge, and a dark line around it that sets it off from a light ground.

use dukui::image::Image;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};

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
    let size = fitted(picture, Size::new(points, points));
    let picture = picture.clone();
    let drawn = canvas::<V>(move |painter, cx| {
        let room = cx.size();
        let middle = |room: f64, size: f64| ((room - size) / 2.0).floor();
        let corner = Point::new(middle(room.width, size.width), middle(room.height, size.height));
        draw(painter, &picture, Rect::new(corner, size), room.height > LINED);
    });
    sized(drawn, points)
}

/// `picture` in the same way, as large as it can be in `room`, of which it
/// takes no more than it needs.
#[must_use]
pub fn print<V: Commands>(picture: &Image, room: Size) -> Element<V> {
    let size = fitted(picture, room);
    let picture = picture.clone();
    let drawn = canvas::<V>(move |painter, cx| {
        draw(painter, &picture, Rect::new(Point::new(0.0, 0.0), cx.size()), true);
    });
    drawn.width(Length::Fixed(size.width)).height(Length::Fixed(size.height))
}

/// Draws `picture` with its edge in `rect`, with the dark line around that if
/// it is to be `lined`.
fn draw(painter: &mut Painter<'_>, picture: &Image, mut rect: Rect, lined: bool) {
    if lined {
        painter.fill(&RoundedRect::new(rect, CORNER + 1.0), black(0.45));
        rect = rect.inset(1.0);
    }
    painter.image(picture, rect);
    let edge = RoundedRect::new(rect.inset(0.5), CORNER);
    painter.stroke(&edge, white(0.8), &StrokeStyle::new(1.0));
}

/// How large `picture` is drawn in `room`: in whole points, so that its edge
/// is sharp.
fn fitted(picture: &Image, room: Size) -> Size {
    let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
    let share = (room.width / width).min(room.height / height).min(1.0);
    // A strip is still to be seen, and its edge takes two points.
    let side = |side: f64, room: f64| (side * share).round().min(room).max(4.0);
    Size::new(side(width, room.width), side(height, room.height))
}
