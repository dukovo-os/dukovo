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
//! `button.*` tokens, which the pointer drags (`grab`); after a touchpad
//! scrolls it is a slim thumb over the content.
//!
//! `.on_scroll` tells the app where the scroll is as it comes to rest and,
//! while it moves, four times a second; `.anchor(Edge::Bottom)` keeps a
//! scroll at its end while its content grows, as long as it is there; and
//! `.snap` brings a coast to rest at a child of the content or a page.
//!
//! A scroll down draws its content, a screen around the view, into a
//! scroll layer, as a list draws its rows (section 35.4): fingers on a
//! touchpad move it and stretch it past an end, a lift's flick coasts and a
//! stretch springs back on the render thread, and the bar's thumb moves
//! with it there, so a busy `run` never stops a scroll that moves. A
//! scroll across or both ways draws into the window's scene, and a wheel
//! or a touchpad moves it by what they say.
//!
//! The keys that nothing else took scroll, too (`stride`): a page, a few
//! lines, or to an end.
//!
//! `.around(room)` puts room round the content inside the scroll. The bar
//! stands in the room at the end, so a page is as wide with a bar as
//! without one, and nothing on it moves when a line more makes it scroll.
//!
//! A scroll across may also follow what its content lays side by side
//! (`follow`), as the column browser's does.

#[cfg(all(test, feature = "testing"))]
mod app_tests;
mod bar;
mod coasting;
mod edge;
mod follow;
mod grab;
mod kinetic;
mod layer;
mod position;
mod shelf;
mod stride;
#[cfg(test)]
mod tests;

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::IntoElement;
use crate::access;
use crate::command::Commands;
use crate::controls::turn::{Turn, is_press, turn_button};
use crate::element::{Act, Element, ElementKind, Kind, MadeAt};
use crate::keep::{Kept, ScrollPlace};
use crate::layout::{Inset, Point, Rect, Size, Vector};
use crate::render::{Painter, ScrollLayer};
use crate::style::Outline;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, ScrollDelta, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::window_tree::paint::Scrolls;

pub(crate) use bar::{Bar, TRACK, paint_bar, paint_thumb};
pub(crate) use coasting::Coasting;
pub(crate) use edge::edge_speed;
pub(crate) use follow::Follow;
use follow::Glide;
use grab::Grab;
use kinetic::{Kinetic, Released};
pub(crate) use layer::{pixels, record, rows, thumb_layer};
#[cfg(feature = "preview")]
pub(crate) use position::PageTurn;
pub use position::{Edge, ScrollPosition, Snap};
pub(crate) use position::{MOVING_EVERY, ScrollOptions, Told, next_page};
pub(crate) use stride::Stride;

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
    options: ScrollOptions,
    /// The content of a scroll across that follows it, and what it says.
    follow: Option<Rc<Follow>>,
    around: Inset,
    /// Whether it is a shelf, with buttons over its ends for a bar.
    is_shelf: bool,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Scrolls `content` down when it is taller than its room.
#[track_caller]
pub fn scroll<C>(content: impl IntoElement<C>) -> Scroll<C> {
    Scroll {
        content: content.into_element(),
        axes: Axes::Down,
        options: ScrollOptions::default(),
        follow: None,
        around: Inset::default(),
        is_shelf: false,
        made: MadeAt::here(),
    }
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

    /// Keeps the scroll at `edge` while its content grows, as long as the
    /// person is there: `Edge::Bottom` for a chat or a log.
    #[must_use]
    pub fn anchor(mut self, edge: Edge) -> Scroll<C> {
        self.options.anchor = Some(edge);
        self
    }

    /// Brings a coast to rest as `snap` says: at the start of a child of
    /// the content, or a page of the scroll's own size on.
    #[must_use]
    pub fn snap(mut self, snap: Snap) -> Scroll<C> {
        self.options.snap = Some(snap);
        self
    }

    /// Leaves `room` round the content, which scrolls with it. The bar has
    /// its place in the room at the end, so the content is as wide with a
    /// bar as without; `.padding(..)` on the content leaves its room beside
    /// the bar.
    #[must_use]
    pub fn around(mut self, room: impl Into<Inset>) -> Scroll<C> {
        self.around = room.into();
        self
    }
}

impl<C> Scroll<C> {
    /// Scrolls across and follows the content, as [`Follow`] says: a wheel
    /// turned up or down is left to what is around it.
    #[must_use]
    pub(crate) fn following(mut self, follow: Rc<Follow>) -> Scroll<C> {
        self.axes = Axes::Across;
        self.follow = Some(follow);
        self
    }

    /// Scrolls across as a shelf does ([`shelf`]): with buttons over its
    /// ends in place of a bar.
    #[must_use]
    pub(crate) fn into_shelf(mut self) -> Scroll<C> {
        self.axes = Axes::Across;
        self.is_shelf = true;
        self
    }

    /// Lays out content lower than the scroll as high as it, so that it can
    /// stand in the middle.
    #[must_use]
    pub(crate) fn filling(mut self) -> Scroll<C> {
        self.options.fills = true;
        self
    }
}

impl<C: Commands> Scroll<C> {
    /// Tells the app where the person has scrolled, with the command
    /// `make` gives: when the scroll comes to rest, and while it moves at
    /// most four times a second.
    #[must_use]
    pub fn on_scroll(mut self, make: impl Fn(ScrollPosition) -> C + 'static) -> Scroll<C> {
        self.options.on_scroll(make);
        self
    }
}

impl<C> IntoElement<C> for Scroll<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let kind = ScrollKind {
            axes: self.axes,
            options: self.options,
            follow: self.follow,
            around: self.around,
            is_shelf: self.is_shelf,
        };
        let mut children = vec![self.content];
        if self.is_shelf {
            children.extend([turn_button(Turn::Back), turn_button(Turn::On)]);
        }
        Element::new(Kind::Widget(Rc::new(kind)), children, false)
            .made(made)
            .modified(|m| m.clip = Some(Outline::Rect))
    }
}

#[derive(Clone)]
struct ScrollKind {
    axes: Axes,
    options: ScrollOptions,
    follow: Option<Rc<Follow>>,
    around: Inset,
    is_shelf: bool,
}

impl ElementKind for ScrollKind {
    fn name(&self) -> &'static str {
        "scroll"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ScrollWidget {
            axes: self.axes,
            options: self.options.clone(),
            told: Told::default(),
            starts: Vec::new(),
            offset: Vector::default(),
            shown: Vector::default(),
            limit: Vector::default(),
            content: Size::default(),
            viewport: Size::default(),
            track: Vector::default(),
            touchpad: false,
            coasting: Coasting::default(),
            moving_to: None,
            returning: None,
            across_before: None,
            grab: None,
            follow: self.follow.clone(),
            around: self.around,
            is_shelf: self.is_shelf,
            spans: Vec::new(),
            glide: None,
            still: false,
            mirrored: false,
        })
    }
}

/// A scroll's widget: where it is scrolled to, and the sizes the bars are
/// drawn from.
pub(crate) struct ScrollWidget {
    axes: Axes,
    /// `.on_scroll`, `.anchor` and `.snap`, as the last view gave them.
    options: ScrollOptions,
    /// When `.on_scroll` tells the app where the scroll is next.
    told: Told,
    /// Where each child of the content starts down it, for `Snap::Items`.
    starts: Vec<f64>,
    /// How far the content is scrolled from its start, in logical pixels;
    /// down, past an end while the content stretches.
    offset: Vector,
    /// `offset` on whole device pixels, where the content is placed and
    /// drawn.
    shown: Vector,
    /// The farthest it scrolls.
    limit: Vector,
    content: Size,
    viewport: Size,
    /// The room the bars' tracks take: across for the down bar, down for
    /// the across bar, each while its bar shows to a mouse.
    track: Vector,
    touchpad: bool,
    /// The kinetic state of a scroll down, the one axis whose layer the
    /// render thread scrolls.
    coasting: Coasting,
    /// The edge `cx.scroll_to` asked for, which the next layout moves to
    /// once it knows how far the content scrolls.
    moving_to: Option<Edge>,
    /// Where the window's last run left the scroll, while the content is
    /// too short to scroll there and nobody has scrolled it since.
    returning: Option<Vector>,
    /// Where the scroll and its glide were across before the layout pass of
    /// this number held them to what the content allowed.
    across_before: Option<(u64, f64, Option<Glide>)>,
    /// The thumb the pointer drags.
    grab: Option<Grab>,
    /// What a following scroll's content says.
    follow: Option<Rc<Follow>>,
    /// The room round the content, in which the bars stand.
    around: Inset,
    is_shelf: bool,
    /// Where each child of a shelf's content is across it.
    spans: Vec<(f64, f64)>,
    /// The way a following scroll or a shelf is on, while it glides.
    glide: Option<Glide>,
    /// Whether the person reduces motion, as the last layout saw.
    still: bool,
    /// Whether the last layout ran right to left, which the places
    /// `reveal` is given are mirrored by.
    mirrored: bool,
}

impl ScrollWidget {
    /// How much of its content its height leaves out, in logical pixels.
    #[cfg(feature = "preview")]
    pub(crate) fn left_out(&self) -> f64 {
        self.limit.y
    }

    /// Shows another part of its content: the next is beside the last, or
    /// at the start further down. Returns whether it is another.
    #[cfg(feature = "preview")]
    pub(crate) fn turn_page(&mut self, turn: PageTurn) -> bool {
        let (at, limit) = (self.offset, self.limit);
        let across = turn.from(at.x, limit.x, self.viewport.width - self.track.x);
        self.offset = match (turn, across) {
            (PageTurn::Next, Some(across)) => Vector::new(across, at.y),
            _ => {
                let down = turn.from(at.y, limit.y, self.viewport.height - self.track.y);
                let start = if down.is_some() && turn == PageTurn::Next { 0.0 } else { at.x };
                Vector::new(across.unwrap_or(start), down.unwrap_or(at.y))
            }
        };
        self.coasting.rested();
        self.offset != at
    }
}

impl AnyWidget for ScrollWidget {
    fn drag_scrolls(&self, point: Point) -> Option<Vector> {
        let speed = |along: bool, at: f64, length: f64, reach: (f64, f64)| {
            along.then(|| edge_speed(at, length, reach)).flatten()
        };
        let (room, track) = (self.viewport, self.track);
        let down = (self.offset.y, self.limit.y);
        let down = speed(self.axes.down(), point.y, room.height - track.y, down);
        // The offset across runs from the side reading starts at.
        let length = room.width - track.x;
        let from_start = if self.mirrored { length - point.x } else { point.x };
        let across = (self.offset.x, self.limit.x);
        let across = speed(self.axes.across(), from_start, length, across);
        (down.is_some() || across.is_some())
            .then(|| Vector::new(across.unwrap_or(0.0), down.unwrap_or(0.0)))
    }

    fn drag_scroll(&mut self, by: Vector) {
        self.returning = None;
        self.offset.x = (self.offset.x + by.x).clamp(0.0, self.limit.x);
        if by.y != 0.0 {
            self.coasting.rested();
            self.offset.y = (self.offset.y + by.y).clamp(0.0, self.limit.y);
        }
    }

    fn inspect(&self) -> Vec<(&'static str, String)> {
        let (at, limit, content) = (self.offset, self.limit, self.content);
        vec![
            ("scrolled", format!("{:.0}, {:.0} of {:.0}, {:.0}", at.x, at.y, limit.x, limit.y)),
            ("content", format!("{:.0} × {:.0}", content.width, content.height)),
        ]
    }

    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ScrollKind>() else { return };
        self.options = kind.options.clone();
        self.follow.clone_from(&kind.follow);
        self.is_shelf = kind.is_shelf;
        if (kind.axes, kind.around) != (self.axes, self.around) {
            (self.axes, self.around) = (kind.axes, kind.around);
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.still = cx.env().reduce_motion;
        self.mirrored = cx.inherited.direction == Direction::RightToLeft;
        let fixed = |down: bool, max: f64| {
            if down || !max.is_finite() { (0.0, f64::INFINITY) } else { (max, max) }
        };
        let (mut min_width, max_width) = fixed(self.axes.across(), room.max.width);
        if self.follow.is_some() && room.max.width.is_finite() {
            min_width = room.max.width;
        }
        let (mut min_height, max_height) = fixed(self.axes.down(), room.max.height);
        if self.options.fills && room.max.height.is_finite() {
            min_height = room.max.height;
        }
        let mut content_room = Constraints {
            min: Size::new(min_width, min_height),
            max: Size::new(max_width, max_height),
        };
        // At the end before the content grows, an anchor at the bottom
        // keeps the scroll there.
        let at_end = self.options.anchor == Some(Edge::Bottom)
            && self.limit.y > 0.0
            && self.offset.y >= self.limit.y - 0.5;
        let around = self.around.px(cx.inherited.tokens);
        // The room round the content once the bars have theirs of it.
        let beside = |track: Vector| {
            let left = |room: f64, track: f64| (room - track).max(0.0);
            Size::new(
                around.start + left(around.end, track.x),
                around.top + left(around.bottom, track.y),
            )
        };
        let measured = |cx: &mut LayoutCx<'_>, room: Constraints, track: Vector| {
            let beside = beside(track);
            let less = |size: Size| {
                Size::new(
                    (size.width - beside.width).max(0.0),
                    (size.height - beside.height).max(0.0),
                )
            };
            let inner = cx.measure(0, Constraints { min: less(room.min), max: less(room.max) });
            Size::new(inner.width + beside.width, inner.height + beside.height)
        };
        let mut content = measured(cx, content_room, Vector::default());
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
            if self.touchpad || self.is_shelf {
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
                content = measured(cx, content_room, track);
            }
        }
        self.content = content;
        self.viewport = viewport;
        self.limit = Vector::new(
            (content.width - (viewport.width - self.track.x)).max(0.0),
            (content.height - (viewport.height - self.track.y)).max(0.0),
        );
        if let Some(edge) = self.moving_to.take() {
            self.go_to(edge);
        } else if let Some(place) = self.returning {
            self.offset = place;
            if place.x <= self.limit.x && place.y <= self.limit.y {
                self.returning = None;
            }
        } else if at_end && !self.coasting.active() {
            self.offset.y = self.limit.y;
        }
        self.follow_wanted();
        self.hold_across(cx.pass_number());
        self.coasting.held_to(self.limit.y);
        // A stretch past an end, and the spring back from it, hold the
        // offset where they put it.
        let down = if self.coasting.active() {
            self.offset.y
        } else {
            self.offset.y.clamp(0.0, self.limit.y)
        };
        self.offset.y = down;
        self.shown = self.offset.snapped(cx.scale());
        let beside = beside(self.track);
        let inner = Size::new(content.width - beside.width, content.height - beside.height);
        let corner = Point::new(around.start - self.shown.x, around.top - self.shown.y);
        cx.place(0, corner, inner);
        cx.children[0].laid.scrolled = self.shown;
        if self.is_shelf {
            self.place_buttons(cx, around.top, inner.height, around.start);
        }
        if self.options.snap == Some(Snap::Items) {
            self.starts = cx.child_rows(0).iter().map(|start| start + around.top).collect();
        }
        viewport
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.axes != Axes::Down || self.limit.y <= 0.0 {
            return self.paint_flat(cx, painter);
        }
        cx.scrolling(
            painter,
            |cx, painter, layers| self.paint_layered(cx, painter, layers),
            |cx, painter| self.paint_flat(cx, painter),
        );
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if let Some(button @ (shelf::BACK | shelf::ON)) = cx.via_child()
            && is_press(event)
        {
            self.turn(cx, if button == shelf::ON { Turn::On } else { Turn::Back });
            return Handled::Yes;
        }
        if let Event::Pointer(pointer) = event {
            return match self.bar_pointer(cx, pointer) {
                Some(handled) => handled,
                None => self.touched(cx, pointer),
            };
        }
        let Event::Scroll(scroll) = event else { return Handled::No };
        if self.is_shelf && !shelf::goes_across(scroll) {
            return Handled::No;
        }
        if scroll.precise() != self.touchpad {
            self.touchpad = scroll.precise();
            cx.relayout();
        }
        let mut delta = scroll.delta();
        if cx.direction() == Direction::RightToLeft {
            delta.x = -delta.x;
        }
        match self.axes {
            Axes::Down => delta.x = 0.0,
            // A wheel turns only down, and moves a scroll that runs across
            // on from where it starts, on whichever side that is.
            // The lists a following scroll holds side by side would hand it
            // the wheel at their ends, and it would run sideways.
            Axes::Across if delta.x == 0.0 && self.follow.is_some() => return Handled::No,
            Axes::Across if delta.x == 0.0 => delta = Vector::new(delta.y, 0.0),
            Axes::Across => delta.y = 0.0,
            Axes::Both => {}
        }
        if self.axes == Axes::Down {
            return self.scrolled_down(cx, scroll, delta.y);
        }
        let wanted = Vector::new(
            (self.offset.x + delta.x).clamp(0.0, self.limit.x),
            (self.offset.y + delta.y).clamp(0.0, self.limit.y),
        );
        if wanted == self.offset {
            return Handled::No;
        }
        self.offset = wanted;
        self.returning = None;
        self.glide = None;
        cx.relayout();
        Handled::Yes
    }

    fn kept(&self) -> Option<Kept> {
        let offset = self.returning.unwrap_or(self.offset);
        // A stretch past an end springs back to it.
        let down = if self.returning.is_some() { offset.y } else { offset.y.min(self.limit.y) };
        let scroll = ScrollPlace { across: offset.x.max(0.0), down: down.max(0.0) };
        Some(Kept { scroll: Some(scroll), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        let along = |runs: bool, place: f64| if runs && place.is_finite() { place } else { 0.0 };
        self.returning = kept.scroll.map(|place| {
            let across = along(self.axes.across(), place.across);
            Vector::new(across, along(self.axes.down(), place.down))
        });
    }

    fn reveal(&mut self, area: Rect) -> bool {
        let (from, view) = (self.offset, self.viewport);
        let mut offset = from;
        let mut glided = false;
        if self.axes.across() {
            let width = view.width - self.track.x;
            // The content runs from the right in a right-to-left region.
            let left = if self.mirrored { view.width - area.right() } else { area.left() };
            if let Some(follow) = &self.follow {
                let start = left + self.shown.x;
                let (start, end) = follow.whole(start, start + area.width(), width);
                glided = self.head_for(start, end);
            } else {
                offset.x = brought(from.x, left, area.width(), width, self.limit.x);
                self.glide = None;
            }
        }
        if self.axes.down() {
            let height = view.height - self.track.y;
            offset.y = brought(from.y, area.top(), area.height(), height, self.limit.y);
        }
        let by = offset - from;
        if by.x.abs().max(by.y.abs()) < SLACK {
            return glided;
        }
        if by.y != 0.0 {
            self.coasting.rested();
            self.coasting.shifted(by.y);
        }
        self.returning = None;
        self.offset = offset;
        true
    }

    fn wants_window(&self) -> bool {
        self.follow.is_some() || self.is_shelf
    }

    fn due(&self) -> Option<Duration> {
        self.glide.map(|glide| glide.due)
    }

    fn tick(&mut self, now: Duration) -> bool {
        let Some(glide) = &mut self.glide else { return false };
        let (across, arrived) = glide.step(now);
        self.offset.x = across;
        if arrived {
            self.glide = None;
        }
        true
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

impl ScrollWidget {
    /// Heads across for the place that shows the content from `start` to
    /// `end`, moving as little as it takes: at once when the person reduces
    /// motion. Returns whether that is elsewhere than where it was headed.
    fn head_for(&mut self, start: f64, end: f64) -> bool {
        let headed = self.glide.map_or(self.offset.x, |glide| glide.to);
        let width = self.viewport.width - self.track.x;
        let to = brought(headed, start - headed, end - start, width, self.limit.x);
        if (to - headed).abs() < SLACK {
            return false;
        }
        self.returning = None;
        if self.still {
            self.glide = None;
            self.offset.x = to;
        } else {
            self.glide = Some(Glide::new(self.offset.x, to));
        }
        true
    }

    /// Heads for the span the content asked for.
    fn follow_wanted(&mut self) {
        if let Some((start, end)) = self.follow.as_ref().and_then(|follow| follow.take_wanted()) {
            self.head_for(start, end);
        }
    }

    /// Keeps the offset across and a glide within what the content now
    /// allows. A page around that finds it needs a bar lays the scroll out
    /// twice in one pass, wider at first: each time starts from where the
    /// scroll was before the pass, or the first would take it away from its
    /// end.
    fn hold_across(&mut self, pass: u64) {
        match self.across_before {
            Some((number, across, glide)) if number == pass => {
                (self.offset.x, self.glide) = (across, glide);
            }
            _ => self.across_before = Some((pass, self.offset.x, self.glide)),
        }
        self.offset.x = self.offset.x.clamp(0.0, self.limit.x);
        if let Some(glide) = &mut self.glide {
            glide.to = glide.to.min(self.limit.x);
            glide.from = glide.from.min(self.limit.x);
        }
    }

    /// Moves a scroll down as the wheel or the fingers say, `delta` of it:
    /// fingers stretch the content past an end, and when they lift a flick
    /// coasts on, which the render thread runs.
    fn scrolled_down(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta, delta: f64) -> Handled {
        let stretches = scroll.precise() && !cx.reduce_motion();
        let (from, page) = (self.offset.y, self.viewport.height - self.track.y);
        let snap = |stop: f64| snapped(self.options.snap, &self.starts, from, page, stop);
        let moved =
            self.coasting.scrolled(self.offset.y, self.limit.y, delta, scroll, stretches, snap);
        self.offset.y = moved.offset;
        if !moved.handled {
            // At its end, the wheel goes to the scroll around it.
            return Handled::No;
        }
        self.returning = None;
        cx.relayout();
        Handled::Yes
    }

    /// A touch on the content stops a coast where it is, and does nothing
    /// more.
    fn touched(&mut self, cx: &mut EventCx<'_>, pointer: &crate::widget::PointerEvent) -> Handled {
        if pointer.phase() != PointerPhase::Down || pointer.button() != Some(PointerButton::Primary)
        {
            return Handled::No;
        }
        let Some(here) = self.coasting.stop(pointer.time().saturating_mul(1_000)) else {
            return Handled::No;
        };
        self.offset.y = here;
        cx.relayout();
        Handled::Yes
    }

    /// Follows the coast or the spring the render thread runs, to where it
    /// is at `now`, so the content around it is drawn and hit-testing finds
    /// it. Returns whether the scroll moves on its own.
    pub(crate) fn follow(&mut self, now: u64) -> bool {
        let Some(offset) = self.coasting.follow(now) else { return false };
        self.offset.y = offset;
        true
    }

    /// Whether each frame says where it is from now on
    /// ([`Coasting::go_by_frames`]). Returns whether it moves on its own.
    pub(crate) fn go_by_frames(&mut self, by_frames: bool) -> bool {
        self.coasting.go_by_frames(by_frames, self.offset.y);
        self.coasting.moving()
    }

    pub(crate) fn offset(&self) -> Vector {
        self.offset
    }

    /// Puts the scroll where it was at `offset`, which the next layout
    /// holds to what there is to scroll.
    pub(crate) fn put_back(&mut self, offset: Vector) {
        self.coasting.rested();
        self.coasting.shifted(offset.y - self.offset.y);
        self.returning = None;
        self.glide = None;
        self.offset = offset;
    }

    /// The render thread that moved the scroll is gone: the scroll stays
    /// where it is, which the next is told.
    pub(crate) fn unmoved(&mut self) {
        self.coasting.unmoved();
    }

    /// What `.on_scroll` sends at `now`, in nanoseconds: where the scroll
    /// is, when it came to rest or a quarter second after it last sent
    /// while it moves.
    pub(crate) fn take_sends(&mut self, now: u64) -> Option<Act> {
        let make = self.options.on_scroll.as_ref()?;
        let moving = self.coasting.active();
        if !self.told.due(self.offset, moving, now) {
            return None;
        }
        Some(make(ScrollPosition::new(self.offset, self.content, self.viewport, moving)))
    }

    /// The render thread's motion of the scroll arrived at `value`, in
    /// device pixels: the scroll is where it stopped.
    pub(crate) fn settled(&mut self, value: f64) {
        if let Some(rest) = self.coasting.settled(self.offset.y, value) {
            self.offset.y = rest;
        }
    }

    /// Has the next layout move the scroll to `edge`, as `cx.scroll_to`
    /// asks. Returns whether the scroll runs along it.
    pub(crate) fn scroll_to(&mut self, edge: Edge) -> bool {
        let along = match edge {
            Edge::Top | Edge::Bottom => self.axes.down(),
            Edge::Start | Edge::End => self.axes.across(),
        };
        if along {
            self.moving_to = Some(edge);
            self.returning = None;
        }
        along
    }

    /// Moves to `edge` along an axis the scroll runs on.
    fn go_to(&mut self, edge: Edge) {
        match edge {
            Edge::Top => self.go_down_to(0.0),
            Edge::Bottom => self.go_down_to(self.limit.y),
            Edge::Start => self.offset.x = 0.0,
            Edge::End => self.offset.x = self.limit.x,
        }
    }

    /// Is at `to` down the content at once.
    fn go_down_to(&mut self, to: f64) {
        self.coasting.rested();
        // The fingers on the touchpad go on from there.
        self.coasting.shifted(to - self.offset.y);
        self.offset.y = to;
    }

    /// Where `stride` takes the scroll, if that is not where it is.
    fn strides_to(&self, stride: Stride) -> Option<f64> {
        if !self.axes.down() {
            return None;
        }
        let (from, limit) = (self.offset.y, self.limit.y);
        let page = self.viewport.height - self.track.y;
        let to = stride.to(from, page, limit);
        let to = match stride {
            Stride::End { .. } => to,
            _ => snapped(self.options.snap, &self.starts, from, page, to).clamp(0.0, limit),
        };
        ((to - from).abs() > SLACK).then_some(to)
    }

    /// How much of the window it shows if `stride` moves it, and none if it
    /// cannot go on that way.
    pub(crate) fn can_stride(&self, stride: Stride) -> Option<f64> {
        self.strides_to(stride).map(|_| self.viewport.width * self.viewport.height)
    }

    /// Goes as far as `stride`.
    pub(crate) fn stride(&mut self, stride: Stride) {
        if let Some(to) = self.strides_to(stride) {
            self.returning = None;
            self.go_down_to(to);
        }
    }

    /// Draws everything into the window's scene.
    fn paint_flat(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let bounds = cx.bounds();
        if self.axes.down() && self.limit.y > 0.0 {
            paint_bar(cx, painter, bounds, &self.bar(bounds, true), true);
        }
        if self.axes.across() && self.limit.x > 0.0 && !self.is_shelf {
            paint_bar(cx, painter, bounds, &self.bar(bounds, false), true);
        }
    }

    /// Draws the content a screen around the view into a scroll layer, the
    /// thumb into a layer that follows it, and the bar's track into the
    /// window's scene.
    fn paint_layered(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, layers: &Scrolls) {
        let bounds = cx.bounds();
        let scale = cx.scale();
        let (top, bottom) = self.recorded(scale);
        let content = record(scale, bounds, self.shown.y, (top, bottom - top), |layer| {
            cx.paint_children(layer);
        });
        let bar = self.bar(bounds, true);
        paint_bar(cx, painter, bounds, &bar, false);
        layers.push(ScrollLayer {
            serial: cx.serial(),
            at: (bounds.left() * scale, bounds.top() * scale),
            size: (pixels(bounds.width() * scale), pixels(bounds.height() * scale)),
            content: Arc::new(content),
            length: rows(self.content.height * scale),
            recorded: rows(top * scale)..rows(bottom * scale),
            going: self.coasting.going(scale),
            scroll: self.coasting.change(self.shown.y, scale),
            offset: self.shown.y * scale,
            headers: Vec::new(),
            thumb: Some(thumb_layer(cx, &bar)),
            marks: Vec::new(),
            index: None,
        });
    }

    /// The content's logical rows the scroll layer holds: the view and a
    /// screen past each side of it, on whole device pixels.
    fn recorded(&self, scale: f64) -> (f64, f64) {
        let view = self.viewport.height;
        let top = (self.shown.y - view).max(0.0);
        let bottom = (self.shown.y + 2.0 * view).min(self.content.height);
        ((top * scale).floor() / scale, (bottom * scale).ceil() / scale)
    }

    /// The bar that runs down the end edge (`down`), or across the bottom,
    /// in `bounds`.
    fn bar(&self, bounds: Rect, down: bool) -> Bar {
        // Each bar stops where the other's track begins, so the two never
        // cross in the corner.
        if down {
            Bar {
                length: bounds.height() - self.track.y,
                content: self.content.height,
                offset: self.shown.y,
                limit: self.limit.y,
                touchpad: self.touchpad,
                down,
                across_track: self.track.x,
            }
        } else {
            Bar {
                length: bounds.width() - self.track.x,
                content: self.content.width,
                offset: self.shown.x,
                limit: self.limit.x,
                touchpad: self.touchpad,
                down,
                across_track: self.track.x,
            }
        }
    }
}

/// The offset that shows what starts `start` into a view `view` long and
/// is `length` long, moved from `at` as little as it takes, up to `limit`.
fn brought(at: f64, start: f64, length: f64, view: f64, limit: f64) -> f64 {
    let past = start + length - view;
    let by = if start < 0.0 && past > 0.0 {
        // It fills the view, whatever of it lies above and below.
        0.0
    } else if start < 0.0 {
        start
    } else {
        // Of what is longer than the view its start shows.
        past.clamp(0.0, start)
    };
    (at + by).clamp(0.0, limit)
}

/// Where a coast from `from` that would stop at `stop` comes to rest, as
/// `snap` says: at the nearest of `starts`, where the content's children
/// start, or one `page` on or back, however hard the flick.
fn snapped(snap: Option<Snap>, starts: &[f64], from: f64, page: f64, stop: f64) -> f64 {
    match snap {
        None => stop,
        Some(Snap::Pages) => next_page(from, page, stop),
        Some(Snap::Items) => {
            let after = starts.partition_point(|start| *start <= stop);
            match (after.checked_sub(1).map(|at| starts[at]), starts.get(after)) {
                (Some(before), Some(next)) if stop - before >= (next - before) / 2.0 => *next,
                (Some(before), _) => before,
                (None, next) => next.copied().unwrap_or(stop),
            }
        }
    }
}
