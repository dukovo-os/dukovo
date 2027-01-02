// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What came at the end that a list follows (`.anchor`): a small button over
//! the rows counts the items that came since the person scrolled away, and
//! goes to them. While the list is at that end, the reader hears of them now
//! and then instead.

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use dukui_tokens::Token;

use super::marks::{Jump, Jumps, Part, part_node};
use super::source::Snapshot;
use super::widget::ListWidget;
use crate::Text;
use crate::access::{self, Action, Role};
use crate::controls::look::{
    Emphasis, Touch, button_face, control_height, face_ink, from_start, paint_on_face,
    paint_triangle,
};
use crate::controls::text;
use crate::element::{Element, ElementKind, IntoElement, Node};
use crate::layout::{Edge, Point, Rect, RoundedRect, Size};
use crate::render::Painter;
use crate::style::ControlSize;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// How long the reader hears nothing more of what came after it heard of it.
const HEARD_EVERY: Duration = Duration::from_secs(10);

/// How many rows next to the end are looked through for one that is still
/// there, to count what came after it. A list that lost them all shows other
/// items.
const LOOKED_THROUGH: usize = 200;

/// How far the button is from the edge of the list.
const GAP: f64 = 10.0;

/// The room at the button's sides, and between its words and its arrow.
const PADDING: f64 = 12.0;

/// How wide the arrow is.
const ARROW: f64 = 8.0;

/// What came at the end that a list follows.
#[derive(Default)]
pub(super) struct News {
    /// How many items came since the person scrolled away from the end.
    waiting: usize,
    /// How many came while the end was shown that the reader has not heard
    /// of.
    unheard: usize,
    /// When the reader last heard of some.
    heard_at: Option<Duration>,
    /// What the reader is to hear next.
    says: Option<Text>,
}

impl ListWidget {
    /// The end the list follows: its last rows, or its first.
    fn followed(&self) -> Option<Edge> {
        self.scrolling.anchor.map(|edge| match edge {
            Edge::Top | Edge::Start => Edge::Top,
            Edge::Bottom | Edge::End => Edge::Bottom,
        })
    }

    /// Whether the end the list follows is in view.
    pub(super) fn is_at_followed_end(&self) -> bool {
        match self.followed() {
            Some(Edge::Top) => self.offset < 0.5,
            Some(_) => self.offset >= self.limit - 0.5,
            None => false,
        }
    }

    /// Counts what came at the end since the items were `last`, now that
    /// the new ones are read. `at_end` says whether the end was in view.
    pub(super) fn count_news(&mut self, last: Option<&Snapshot>, at_end: bool) {
        if self.scrolling.tells_new.is_none() {
            return;
        }
        let Some((last, now)) = last.zip(self.snapshot.as_ref()) else { return };
        let from_end = |at: usize, len: usize| match self.followed() {
            Some(Edge::Top) => at,
            _ => len - 1 - at,
        };
        let looked = if self.source.goes_on(last, now) { LOOKED_THROUGH } else { 0 };
        let stays = (0..last.len.min(looked)).find_map(|back| {
            let was = from_end(back, last.len);
            let at = self.source.position_since(now, &self.source.item_key(last, was), was)?;
            Some(from_end(at, now.len))
        });
        let news = &mut self.news;
        match stays {
            Some(came) if at_end => news.unheard += came,
            Some(came) => news.waiting = (news.waiting + came).min(now.len),
            // These are other items, of which none came at an end.
            None => (news.waiting, news.unheard) = (0, 0),
        }
    }

    /// Forgets what waits once the end is in view, and has the host build
    /// the parts without the button.
    pub(super) fn note_end(&mut self) {
        if self.news.waiting > 0 && self.is_at_followed_end() {
            self.news.waiting = 0;
            self.restate = true;
        }
    }

    /// The button that says how many items wait.
    pub(super) fn news_button(&self) -> Option<Rc<Node>> {
        let words = self.scrolling.tells_new.as_ref()?;
        if self.news.waiting == 0 || self.is_at_followed_end() {
            return None;
        }
        let name = words(self.news.waiting);
        let shown: Element<()> = text(name.clone()).caption().into_element();
        let kind = NewsKind { name, up: self.followed() == Some(Edge::Top), jumps: self.jumps() };
        Some(part_node(kind, Part::News, vec![shown.node]))
    }

    /// Where the button of `size` is in a list of `bounds`: in the middle,
    /// at the end it goes to.
    pub(super) fn news_origin(&self, bounds: Rect, size: Size) -> Point {
        let across = ((bounds.width() - size.width) / 2.0).max(0.0);
        let down = match self.followed() {
            Some(Edge::Top) => GAP,
            _ => bounds.height() - GAP - size.height,
        };
        Point::new(across, down.max(0.0))
    }

    /// Scrolls to the end the list follows.
    pub(super) fn go_to_news(&mut self) {
        self.moving_to = self.followed();
    }

    /// When the reader is to hear of what came next.
    pub(super) fn news_due(&self) -> Option<Duration> {
        let heard = self.news.heard_at.map_or(Duration::ZERO, |at| at + HEARD_EVERY);
        (self.news.unheard > 0).then_some(heard)
    }

    /// Has the reader hear of what came by `now`, where the person is still
    /// at the end. Returns whether it is to hear something.
    pub(super) fn tell_news(&mut self, now: Duration) -> bool {
        if self.news_due().is_none_or(|due| due > now) {
            return false;
        }
        let came = std::mem::take(&mut self.news.unheard);
        let words = self.scrolling.tells_new.as_ref().filter(|_| self.is_at_followed_end());
        let Some(words) = words else { return false };
        self.news.says = Some(words(came));
        self.news.heard_at = Some(now);
        true
    }

    /// What the reader is to hear now.
    pub(super) fn take_news(&mut self) -> Option<Text> {
        self.news.says.take()
    }
}

/// The button that goes to what came.
#[derive(Clone)]
struct NewsKind {
    name: Text,
    /// Whether what came is above.
    up: bool,
    jumps: Jumps,
}

impl ElementKind for NewsKind {
    fn name(&self) -> &'static str {
        "list_news"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(NewsWidget { kind: self.clone(), touch: Touch::default() })
    }
}

struct NewsWidget {
    kind: NewsKind,
    touch: Touch,
}

impl AnyWidget for NewsWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<NewsKind>() {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let sides = 3.0 * PADDING + ARROW;
        let words = cx.measure(0, Constraints::loose(room.deflate(sides, 0.0).max));
        let height = control_height(cx.inherited.tokens, ControlSize::Regular).max(words.height);
        cx.place(0, Point::new(PADDING, (height - words.height) / 2.0), words);
        room.fit(Size::new(words.width + sides, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let face = self.touch.face();
        // A button's face lets what is behind it through, and rows are.
        let ground = RoundedRect::new(bounds, cx.token_size("corner.button"));
        painter.fill(&ground, cx.color(Token::Pane));
        button_face(cx, painter, bounds, face, Emphasis::Plain);
        paint_on_face(cx, painter, face);
        let start = bounds.width() - PADDING - ARROW;
        let left = from_start(bounds, cx.direction(), start, ARROW);
        let center = Point::new(left + ARROW / 2.0, bounds.center().y);
        let ink = face_ink(cx, face, true);
        paint_triangle(painter, center, self.kind.up, ink);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        // Its keys are End and Home, which the rows take.
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            self.kind.jumps.set(Some(Jump::News));
            cx.relayout();
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(self.kind.name.clone());
        node.add_action(Action::Default);
    }
}
