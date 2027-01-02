// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scroll bar a scroll and a list draw: a 10 px track with a thumb
//! drawn as a button is, from the `button.*` tokens, or after a touchpad
//! scrolls a slim thumb over the content.

use crate::layout::{Point, Rect, RoundedRect, Size};
use crate::render::{Painter, StrokeStyle};
use crate::style::Gradient;
use crate::widget::PaintCx;
use crate::window_tree::env::Direction;

/// The width of the track a mouse's scroll bar takes beside the content.
pub(crate) const TRACK: f64 = 10.0;

/// The width of a touchpad's thumb over the content, and its margin from
/// the edge.
const SLIM: f64 = 4.0;
const SLIM_MARGIN: f64 = 2.0;

/// The shortest a thumb is, so it can always be seen.
const THUMB_LEAST: f64 = 20.0;

/// One bar, as the widget that scrolls sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar {
    /// How long its track is.
    pub(crate) length: f64,
    /// How long the content is along it.
    pub(crate) content: f64,
    /// How far the content is scrolled along it.
    pub(crate) offset: f64,
    /// The farthest it scrolls; more than zero, as a bar shows only then.
    pub(crate) limit: f64,
    /// Whether a touchpad scrolled it last, which slims the bar.
    pub(crate) touchpad: bool,
    /// Whether it runs down the end edge, or else across the bottom.
    pub(crate) down: bool,
    /// The room the down bar's track takes across, which the across bar
    /// keeps clear of in a language read right to left.
    pub(crate) across_track: f64,
}

impl Bar {
    /// How far along the bar, whose track is `track`, the point `at` is,
    /// from the end where the thumb is while nothing is scrolled.
    pub(crate) fn along(&self, track: Rect, at: Point, direction: Direction) -> f64 {
        match direction {
            _ if self.down => at.y - track.top(),
            Direction::LeftToRight => at.x - track.left(),
            Direction::RightToLeft => track.right() - at.x,
        }
    }

    /// The thumb's length and how far along the track it starts.
    pub(crate) fn thumb(&self) -> (f64, f64) {
        let length =
            (self.length * self.length / self.content.max(1.0)).max(THUMB_LEAST).min(self.length);
        let offset = self.offset.clamp(0.0, self.limit);
        let along =
            if self.limit > 0.0 { (self.length - length) * offset / self.limit } else { 0.0 };
        (length, along)
    }

    /// The track's place in `bounds`, the scrolling widget's.
    pub(crate) fn track(&self, bounds: Rect, direction: Direction) -> Rect {
        let (thickness, inset) = if self.touchpad { (SLIM, SLIM_MARGIN) } else { (TRACK, 0.0) };
        let at_end = |start: f64, end: f64, start_side: bool| {
            if start_side { start + inset } else { end - inset - thickness }
        };
        if self.down {
            let left = at_end(bounds.left(), bounds.right(), direction == Direction::RightToLeft);
            Rect::new(Point::new(left, bounds.top()), Size::new(thickness, self.length))
        } else {
            let top = at_end(bounds.top(), bounds.bottom(), false);
            let left = match direction {
                Direction::LeftToRight => bounds.left(),
                Direction::RightToLeft => bounds.left() + self.across_track,
            };
            Rect::new(Point::new(left, top), Size::new(self.length, thickness))
        }
    }
}

/// Draws `bar` in `bounds`, the scrolling widget's: its track, and its
/// thumb unless `with_thumb` is false, as when the thumb has a layer of
/// its own that the render thread moves.
pub(crate) fn paint_bar(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    bar: &Bar,
    with_thumb: bool,
) {
    let track = bar.track(bounds, cx.direction());
    if !bar.touchpad {
        painter.fill(&track, cx.color(dukui_tokens::Token::Sunken));
    }
    if with_thumb {
        paint_thumb(cx, painter, bar.thumb_rect(track, cx.direction()), bar.down);
    }
}

impl Bar {
    /// The thumb's place on `track`: a bar across starts at the side that
    /// reading does, as its content.
    pub(crate) fn thumb_rect(&self, track: Rect, direction: Direction) -> Rect {
        let (length, along) = self.thumb();
        let along = match direction {
            Direction::RightToLeft if !self.down => track.width() - along - length,
            _ => along,
        };
        let rect = if self.down {
            Rect::new(
                Point::new(track.left(), track.top() + along),
                Size::new(track.width(), length),
            )
        } else {
            Rect::new(
                Point::new(track.left() + along, track.top()),
                Size::new(length, track.height()),
            )
        };
        rect.inset(if self.touchpad { 0.0 } else { 1.0 })
    }
}

impl Bar {
    /// How far along the thumb a press at `at` holds it, or none for a press
    /// beside the track in `bounds`. One on the track beside the thumb brings
    /// its middle there.
    pub(crate) fn hold(&self, bounds: Rect, at: Point, direction: Direction) -> Option<f64> {
        let track = self.track(bounds, direction);
        let (length, start) = self.thumb();
        let along = self.along(track, at, direction) - start;
        let held = if (0.0..=length).contains(&along) { along } else { length / 2.0 };
        track.contains(at).then_some(held)
    }

    /// How far the content is scrolled when the thumb, held `held` along it,
    /// is under `at`.
    pub(crate) fn held_to(&self, bounds: Rect, at: Point, held: f64, direction: Direction) -> f64 {
        let (length, _) = self.thumb();
        let from = self.along(self.track(bounds, direction), at, direction) - held;
        (from / (self.length - length).max(1.0)).clamp(0.0, 1.0) * self.limit
    }
}

/// Draws a thumb at `thumb`, shaded across a bar that runs `down` or
/// along.
pub(crate) fn paint_thumb(cx: &PaintCx<'_>, painter: &mut Painter<'_>, thumb: Rect, down: bool) {
    let shape = RoundedRect::new(thumb, thumb.width().min(thumb.height()) / 2.0);
    let (from, to) = if down {
        (Point::new(thumb.left(), thumb.top()), Point::new(thumb.right(), thumb.top()))
    } else {
        (Point::new(thumb.left(), thumb.top()), Point::new(thumb.left(), thumb.bottom()))
    };
    let stops = [
        (0.0, cx.color_named("button.fill.1")),
        (0.45, cx.color_named("button.fill.2")),
        (0.55, cx.color_named("button.fill.3")),
        (1.0, cx.color_named("button.fill.4")),
    ];
    painter.fill(&shape, Gradient::linear(from, to, stops));
    painter.stroke(&shape, cx.color_named("button.border"), &StrokeStyle::new(1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(offset: f64) -> Bar {
        Bar {
            length: 200.0,
            content: 1_000.0,
            offset,
            limit: 800.0,
            touchpad: false,
            down: true,
            across_track: 0.0,
        }
    }

    #[test]
    fn the_thumb_is_the_share_of_the_content_in_view_and_runs_the_track() {
        assert_eq!(bar(0.0).thumb(), (40.0, 0.0));
        assert_eq!(bar(400.0).thumb(), (40.0, 80.0));
        assert_eq!(bar(800.0).thumb(), (40.0, 160.0));
        // A stretch past either end holds the thumb at that end.
        assert_eq!(bar(-30.0).thumb(), (40.0, 0.0));
        assert_eq!(bar(900.0).thumb(), (40.0, 160.0));
    }

    #[test]
    fn a_held_thumb_follows_the_pointer_from_where_it_was_taken() {
        let bounds = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 200.0));
        let ltr = Direction::LeftToRight;
        let bar = bar(400.0);
        // The thumb is from 80 to 120.
        assert_eq!(bar.hold(bounds, Point::new(50.0, 90.0), ltr), None);
        let held = bar.hold(bounds, Point::new(95.0, 90.0), ltr).unwrap();
        assert_eq!(held, 10.0);
        assert_eq!(bar.held_to(bounds, Point::new(95.0, 90.0), held, ltr), 400.0);
        assert_eq!(bar.held_to(bounds, Point::new(20.0, 500.0), held, ltr), 800.0);
        let middle = bar.hold(bounds, Point::new(95.0, 10.0), ltr).unwrap();
        assert_eq!(middle, 20.0, "a press beside it takes its middle");
    }

    #[test]
    fn a_thumb_across_starts_at_the_side_that_reading_does() {
        let across = Bar { down: false, ..bar(200.0) };
        let track = Rect::new(Point::new(10.0, 90.0), Size::new(200.0, TRACK));
        let thumb = |direction| across.thumb_rect(track, direction);
        assert_eq!(across.thumb(), (40.0, 40.0));
        assert_eq!(thumb(Direction::LeftToRight).left(), 51.0, "with a pixel around it");
        assert_eq!(thumb(Direction::RightToLeft).right(), 169.0);
    }

    #[test]
    fn a_thumb_over_a_million_rows_stays_large_enough_to_see() {
        let long = Bar { content: 24_000_000.0, ..bar(0.0) };
        assert_eq!(long.thumb().0, THUMB_LEAST);
    }
}
