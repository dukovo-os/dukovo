// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `capture_view(&stream, description)`: a small picture of what the app
//! captures, as the person who shares it wants to see it.
//!
//! It fills the width it is given and is as tall as a screen of that width,
//! so that nothing around it moves when a window that is captured changes its
//! shape; the frame stands whole in the middle. The CPU pool makes each
//! picture from the newest frame, at the size it is drawn, at most fifteen
//! times a second. It never holds back a task that reads the frames. Before
//! the first frame and after the end only its ground shows.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::Waker;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_tokens::Token;

use super::{CaptureStream, Feed};
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, Kind};
use crate::image::Image;
use crate::pool::ask::Ask;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::{IntoElement, Priority, Text, log};

/// How long a picture shows at the least: more a second cost work that a
/// small preview does not show.
const PACE: Duration = Duration::from_nanos(1_000_000_000 / 15);

/// Its width where nothing bounds it, in points.
const WIDTH: f64 = 320.0;

/// Its height as a share of its width: a screen's.
const TALL: f64 = 9.0 / 16.0;

/// A small picture of what a [`CaptureStream`] captures, built with
/// [`capture_view`].
#[derive(Clone)]
pub struct CaptureView {
    /// Not the stream, which the view would keep going.
    feed: Arc<Feed>,
    description: Text,
}

/// A small picture of what `stream` captures, in all the width it is given:
/// `.width(..)` says how large. A screen reader reads it as an image with the
/// name `description`, which says what is shared, and that it is shared now.
#[must_use]
pub fn capture_view(stream: &CaptureStream, description: impl Into<Text>) -> CaptureView {
    CaptureView { feed: Arc::clone(&stream.feed), description: description.into() }
}

impl PartialEq for CaptureView {
    fn eq(&self, other: &CaptureView) -> bool {
        Arc::ptr_eq(&self.feed, &other.feed) && self.description == other.description
    }
}

impl std::fmt::Debug for CaptureView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("CaptureView");
        shown.field("description", &self.description).finish_non_exhaustive()
    }
}

impl<C> IntoElement<C> for CaptureView {
    fn into_element(self) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false)
    }
}

impl ElementKind for CaptureView {
    fn name(&self) -> &'static str {
        "capture_view"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CaptureWidget {
            kind: self.clone(),
            waker: cx.env.pictures.waker(),
            picture: None,
            made_of: None,
            asked: None,
            next: Duration::ZERO,
            room: Cell::default(),
        })
    }
}

/// The widget half.
struct CaptureWidget {
    kind: CaptureView,
    waker: Option<Waker>,
    picture: Option<Image>,
    /// What the last picture was asked for of: the number of the frame and the
    /// room in pixels.
    made_of: Option<(u64, (u32, u32))>,
    /// The picture under way: none where the frame could not be read.
    asked: Option<Ask<Option<Image>>>,
    /// The earliest time for the next one, on the window's clock.
    next: Duration,
    /// The room it was painted in, in pixels.
    room: Cell<(u32, u32)>,
}

impl CaptureWidget {
    /// What the next picture is made of, if there is anything new.
    fn wants(&self) -> Option<(u64, (u32, u32))> {
        let room = Some(self.room.get()).filter(|(width, height)| *width > 0 && *height > 0)?;
        let wants = Some((self.kind.feed.newest_number()?, room));
        wants.filter(|_| self.asked.is_none() && wants != self.made_of)
    }

    /// Whether it shows a picture of a capture that is over.
    fn is_late(&self) -> bool {
        self.picture.is_some() && self.kind.feed.has_ended()
    }
}

impl AnyWidget for CaptureWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<CaptureView>() else { return };
        if !Arc::ptr_eq(&kind.feed, &self.kind.feed) {
            (self.picture, self.made_of, self.asked) = (None, None, None);
            cx.repaint();
        }
        if *kind != self.kind {
            cx.accessibility_changed();
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { WIDTH };
        let width = width.min(room.max.height / TALL);
        room.fit(Size::new(width, width * TALL))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        self.room.set(pixels(bounds.size, cx.scale()));
        painter.fill(&bounds, cx.color(Token::Sunken));
        if let Some(picture) = self.picture.as_ref().filter(|_| !self.kind.feed.has_ended()) {
            let of = Size::new(f64::from(picture.width()), f64::from(picture.height()));
            painter.image(picture, within(bounds, of));
        }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn due(&self) -> Option<Duration> {
        if self.is_late() || self.asked.as_ref().is_some_and(Ask::is_ready) {
            return Some(Duration::ZERO);
        }
        self.wants().map(|_| self.next)
    }

    fn tick(&mut self, now: Duration) -> bool {
        if self.is_late() {
            (self.picture, self.asked) = (None, None);
            return true;
        }
        let made = self.asked.as_ref().and_then(Ask::take);
        if let Some(made) = &made {
            self.asked = None;
            // One that cannot be read leaves the last.
            self.picture = made.clone().or(self.picture.take());
        }
        if now >= self.next
            && let Some((number, room)) = self.wants()
            && let Some((newest, frame)) = self.kind.feed.newest()
        {
            debug_assert!(newest >= number);
            self.next = now + PACE;
            self.made_of = Some((newest, room));
            let work = move || {
                let (width, height) = shrunk(frame.size(), room);
                let picture = frame.small(width, height);
                if let Err(error) = &picture {
                    log::info(format_args!("a frame of a capture cannot be read: {error}"));
                }
                picture.ok()
            };
            self.asked = Some(Ask::start(Priority::UserInitiated, self.waker.clone(), work));
        }
        made.is_some()
    }

    #[cfg(feature = "testing")]
    fn settle(&mut self) -> bool {
        // The newest frame shows, whenever the last one did.
        self.wants().is_some() && std::mem::take(&mut self.next) > Duration::ZERO
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Image);
        node.set_name(self.kind.description.clone());
        if !self.kind.feed.has_ended() {
            node.set_value_text(Text::message("dukui-capture-shared"));
        }
    }
}

/// `size` at `scale` in whole pixels.
fn pixels(size: Size, scale: f64) -> (u32, u32) {
    // Clamped to a picture's range first, so the cast cannot truncate.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
    let side = |length: f64| (length * scale).round().clamp(0.0, f64::from(u16::MAX)) as u32;
    (side(size.width), side(size.height))
}

/// The size of a picture of a frame of `of` pixels that is whole in `room`,
/// and never larger than the frame.
fn shrunk((width, height): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let share = |side: u32, room: u32| f64::from(room) / f64::from(side);
    let share = share(width, room.0).min(share(height, room.1)).min(1.0);
    pixels(Size::new(f64::from(width), f64::from(height)), share)
}

/// The place of a picture of `of` in the middle of `bounds`, whole and as
/// large as there is room for.
fn within(bounds: Rect, of: Size) -> Rect {
    let share = (bounds.width() / of.width).min(bounds.height() / of.height);
    let size = of * share;
    let left = bounds.left() + (bounds.width() - size.width) / 2.0;
    let top = bounds.top() + (bounds.height() - size.height) / 2.0;
    Rect::new(Point::new(left, top), size)
}
