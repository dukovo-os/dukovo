// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `scroll(content)`: content larger than its room, moved by the wheel and
//! the touchpad (section 11.6 of the design), with the canvas's scroll bar.
//!
//! The scroll position is the widget's own state, so it stays where the
//! person left it from view to view. A scroll places its content moved by
//! the position, in whole device pixels, so the content's places in the
//! window, its hit-testing and its accessibility bounds follow the scroll
//! with no transform of their own. A scroll that cannot move further in a
//! direction leaves the wheel to the scroll around it.
//!
//! The bar is a 10 px track with a thumb drawn as a button is, from the
//! `button.*` tokens; after a touchpad scrolls it is a slim thumb over the
//! content. Keys come with PR 3a, and coasting and the moving thumb with
//! PR 4a.

use std::any::Any;
use std::rc::Rc;

use crate::IntoElement;
use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::layout::{Point, Rect, RoundedRect, Size, Vector};
use crate::render::{Painter, StrokeStyle};
use crate::style::{Gradient, Outline};
use crate::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use crate::window_tree::env::Direction;

/// The width of the track a mouse's scroll bar takes beside the content.
const TRACK: f64 = 10.0;

/// The width of a touchpad's thumb over the content, and its margin from
/// the edge.
const SLIM: f64 = 4.0;
const SLIM_MARGIN: f64 = 2.0;

/// The shortest a thumb is, so it can always be seen.
const THUMB_LEAST: f64 = 20.0;

/// How far a length may pass another before it counts as larger.
const SLACK: f64 = 1e-6;

/// Which ways a scroll moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axes {
    Down,
    Across,
    Both,
}

impl Axes {
    fn down(self) -> bool {
        self != Axes::Across
    }

    fn across(self) -> bool {
        self != Axes::Down
    }
}

/// A scroll being described; it scrolls down unless told otherwise.
pub struct Scroll<C> {
    content: Element<C>,
    axes: Axes,
}

/// Scrolls `content` down when it is taller than its room.
pub fn scroll<C>(content: impl IntoElement<C>) -> Scroll<C> {
    Scroll { content: content.into_element(), axes: Axes::Down }
}

impl<C> Scroll<C> {
    /// Scrolls along the reading direction instead.
    #[must_use]
    pub fn horizontal(mut self) -> Scroll<C> {
        self.axes = Axes::Across;
        self
    }

    /// Scrolls both ways.
    #[must_use]
    pub fn both(mut self) -> Scroll<C> {
        self.axes = Axes::Both;
        self
    }
}

impl<C> IntoElement<C> for Scroll<C> {
    fn into_element(self) -> Element<C> {
        let kind = ScrollKind { axes: self.axes };
        Element::new(Kind::Widget(Rc::new(kind)), vec![self.content], false)
            .modified(|m| m.clip = Some(Outline::Rect))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollKind {
    axes: Axes,
}

impl ElementKind for ScrollKind {
    fn name(&self) -> &'static str {
        "scroll"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn Widget> {
        Box::new(ScrollWidget {
            axes: self.axes,
            offset: Vector::default(),
            limit: Vector::default(),
            content: Size::default(),
            viewport: Size::default(),
            track: Vector::default(),
            touchpad: false,
        })
    }
}

/// A scroll's widget: where it is scrolled to, and the sizes the bars are
/// drawn from.
pub(crate) struct ScrollWidget {
    axes: Axes,
    /// How far the content is scrolled from its start, in whole device
    /// pixels.
    pub(crate) offset: Vector,
    /// The farthest it scrolls.
    limit: Vector,
    content: Size,
    viewport: Size,
    /// The room the bars' tracks take: across for the down bar, down for
    /// the across bar, each while its bar shows to a mouse.
    track: Vector,
    touchpad: bool,
}

impl Widget for ScrollWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<ScrollKind>()
            && kind.axes != self.axes
        {
            self.axes = kind.axes;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let fixed = |down: bool, max: f64| {
            if down || !max.is_finite() { (0.0, f64::INFINITY) } else { (max, max) }
        };
        let (min_width, max_width) = fixed(self.axes.across(), room.max.width);
        let (min_height, max_height) = fixed(self.axes.down(), room.max.height);
        let mut content_room = Constraints {
            min: Size::new(min_width, min_height),
            max: Size::new(max_width, max_height),
        };
        let mut content = cx.measure(0, content_room);
        let viewport = room.fit(content);
        self.track = Vector::default();
        // A mouse's track takes room beside the content once it shows: a
        // content held to the room on the other axis is measured again,
        // smaller, and one free on both shows less of itself. A track can
        // make the other axis's bar show, so the bars are looked at again
        // once; each axis's room narrows at most once.
        let fixed_width = !self.axes.across() && max_width.is_finite();
        let fixed_height = !self.axes.down() && max_height.is_finite();
        for _ in 0..2 {
            if self.touchpad {
                break;
            }
            let shows_down = self.axes.down()
                && (fixed_width || self.axes.across())
                && content.height > viewport.height - self.track.y + SLACK;
            let shows_across = self.axes.across()
                && (fixed_height || self.axes.down())
                && content.width > viewport.width - self.track.x + SLACK;
            let track = Vector::new(
                if shows_down { TRACK } else { 0.0 },
                if shows_across { TRACK } else { 0.0 },
            );
            if track == self.track {
                break;
            }
            self.track = track;
            if fixed_width {
                let narrower = (max_width - track.x).max(0.0);
                content_room.min.width = narrower;
                content_room.max.width = narrower;
            }
            if fixed_height {
                let lower = (max_height - track.y).max(0.0);
                content_room.min.height = lower;
                content_room.max.height = lower;
            }
            if fixed_width || fixed_height {
                content = cx.measure(0, content_room);
            }
        }
        self.content = content;
        self.viewport = viewport;
        self.limit = Vector::new(
            (content.width - (viewport.width - self.track.x)).max(0.0),
            (content.height - (viewport.height - self.track.y)).max(0.0),
        );
        self.offset = Vector::new(
            self.offset.x.clamp(0.0, self.limit.x),
            self.offset.y.clamp(0.0, self.limit.y),
        )
        .snapped(cx.scale());
        cx.place(0, Point::new(-self.offset.x, -self.offset.y), content);
        viewport
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let bounds = cx.bounds();
        if self.axes.down() && self.limit.y > 0.0 {
            self.paint_bar(cx, painter, bounds, true);
        }
        if self.axes.across() && self.limit.x > 0.0 {
            self.paint_bar(cx, painter, bounds, false);
        }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Scroll(scroll) = event else { return Handled::No };
        if scroll.precise() != self.touchpad {
            self.touchpad = scroll.precise();
            cx.relayout();
        }
        let mut delta = scroll.delta();
        match self.axes {
            Axes::Down => delta.x = 0.0,
            // A wheel turns only down, and moves a scroll that runs across.
            Axes::Across if delta.x == 0.0 => delta = Vector::new(delta.y, 0.0),
            Axes::Across => delta.y = 0.0,
            Axes::Both => {}
        }
        if cx.direction() == Direction::RightToLeft {
            delta.x = -delta.x;
        }
        let wanted = Vector::new(
            (self.offset.x + delta.x).clamp(0.0, self.limit.x),
            (self.offset.y + delta.y).clamp(0.0, self.limit.y),
        );
        if wanted == self.offset {
            return Handled::No;
        }
        self.offset = wanted;
        cx.relayout();
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

impl ScrollWidget {
    /// Draws the bar that runs down the end edge (`down`), or across the
    /// bottom.
    fn paint_bar(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, down: bool) {
        // Each bar stops where the other's track begins, so the two never
        // cross in the corner.
        let (length, content, offset, limit) = if down {
            (bounds.height() - self.track.y, self.content.height, self.offset.y, self.limit.y)
        } else {
            (bounds.width() - self.track.x, self.content.width, self.offset.x, self.limit.x)
        };
        let thumb_length = (length * length / content.max(1.0)).max(THUMB_LEAST).min(length);
        let along = (length - thumb_length) * offset / limit;
        let (thickness, inset) = if self.touchpad { (SLIM, SLIM_MARGIN) } else { (TRACK, 0.0) };
        let at_end = |start: f64, end: f64, start_side: bool| {
            if start_side { start + inset } else { end - inset - thickness }
        };
        let track = if down {
            let left =
                at_end(bounds.left(), bounds.right(), cx.direction() == Direction::RightToLeft);
            Rect::new(Point::new(left, bounds.top()), Size::new(thickness, length))
        } else {
            let top = at_end(bounds.top(), bounds.bottom(), false);
            let left = match cx.direction() {
                Direction::LeftToRight => bounds.left(),
                Direction::RightToLeft => bounds.left() + self.track.x,
            };
            Rect::new(Point::new(left, top), Size::new(length, thickness))
        };
        if !self.touchpad {
            painter.fill(&track, cx.color(dukui_tokens::Token::Sunken));
        }
        let thumb = if down {
            Rect::new(
                Point::new(track.left(), track.top() + along),
                Size::new(thickness, thumb_length),
            )
        } else {
            Rect::new(
                Point::new(track.left() + along, track.top()),
                Size::new(thumb_length, thickness),
            )
        }
        .inset(if self.touchpad { 0.0 } else { 1.0 });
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
}
