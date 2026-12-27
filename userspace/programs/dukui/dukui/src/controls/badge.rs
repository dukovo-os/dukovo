// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A count in a pill: the badge of a button (section 12) and, as
//! `.badge(count)` on an element, the one at the end of a list's row
//! (section 13.1). And `badge(words)`, a few words in a pill that stands by
//! itself.
//!
//! The drawing is shared: [`lay_out`], [`width`] and [`paint`] make and draw
//! the pill. A button draws one itself; any other element that takes
//! `.badge` is wrapped in a [`BadgedKind`], whose widget gives the count the
//! room at the element's end and draws it there. The screen reader reads the
//! count after the name of the row the element is in, as "3 unread", or as
//! the words `.badge_label` gives, which `window_tree::access` carries up to
//! that row's description.
//!
//! A count that reads wrong or is not drawn: a count of 0 shows and reads
//! nothing by design; `.badge_label` without a `.badge` before it is a bug
//! that a debug build panics on.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::look::from_start;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::log;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Room between what a badge follows and the badge.
pub(crate) const GAP: f64 = 5.0;

/// How tall a badge is.
const HEIGHT: f64 = 16.0;

/// How much smaller a badge's count is set than a label.
const COUNT_SIZE: f32 = 10.5;

/// A count as a badge shows it, in the person's number format.
pub(crate) fn words(count: u32) -> Text {
    Text::message("dukui-badge-count").arg("count", count)
}

/// What the screen reader reads of a count of `count`: the words `label`
/// gives, or "3 unread".
pub(crate) fn spoken(count: u32, label: Option<&Text>) -> Text {
    label.cloned().unwrap_or_else(|| Text::message("dukui-badge-unread").arg("count", count))
}

/// The count set in the badge's type.
pub(crate) fn lay_out(cx: &LayoutCx<'_>, count: u32) -> Arc<Laid> {
    let style = TextStyle::body().size(COUNT_SIZE).weight(Weight::Bold);
    cx.line(&cx.env().text(&words(count)), &style, None)
}

/// How wide a badge is: its count with room at each end, and never
/// narrower than it is tall.
pub(crate) fn width(count: &Laid) -> f64 {
    (count.size().width + 8.0).max(HEIGHT)
}

/// Draws the badge of `count` with its left edge at `left`, in the middle
/// of `bounds` from top to bottom.
pub(crate) fn paint(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    count: &Laid,
    left: f64,
    bounds: Rect,
) {
    let width = width(count);
    let top = bounds.top() + ((bounds.height() - HEIGHT) / 2.0).round();
    let pill = Rect::new(Point::new(left, top), Size::new(width, HEIGHT));
    painter.fill(&RoundedRect::new(pill, HEIGHT / 2.0), cx.color_named("badge.fill"));
    let text_at = Point::new(
        left + ((width - count.size().width) / 2.0).round(),
        top + ((HEIGHT - count.size().height) / 2.0).round(),
    );
    count.paint(painter, text_at, cx.color_named("badge.text"), Antialias::Gray);
}

/// `element` with a badge of `count` at its end.
pub(crate) fn counted<C>(element: Element<C>, count: u32) -> Element<C> {
    match kind_of(&element) {
        Some(kind) => with_kind(element, BadgedKind { count, ..kind }),
        None => {
            let kind = BadgedKind { count, label: None };
            Element::new(Kind::Widget(Rc::new(kind)), vec![element], false)
        }
    }
}

/// `element`, which `.badge` made, with `label` as the words that are
/// read in place of the count's.
pub(crate) fn labeled<C>(element: Element<C>, label: Text) -> Element<C> {
    match kind_of(&element) {
        Some(kind) => with_kind(element, BadgedKind { label: Some(label), ..kind }),
        None => {
            log::bug(format_args!("`.badge_label` is for an element that `.badge` came before"));
            element
        }
    }
}

/// The kind of `element` when it is a badge's wrapper.
fn kind_of<C>(element: &Element<C>) -> Option<BadgedKind> {
    let Kind::Widget(kind) = &element.node.kind else { return None };
    let kind: &dyn Any = kind.as_ref();
    kind.downcast_ref::<BadgedKind>().cloned()
}

fn with_kind<C>(mut element: Element<C>, kind: BadgedKind) -> Element<C> {
    Rc::make_mut(&mut element.node).kind = Kind::Widget(Rc::new(kind));
    element
}

/// The element `.badge` makes: the element, which is its one child, and
/// the count at its end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BadgedKind {
    count: u32,
    label: Option<Text>,
}

impl ElementKind for BadgedKind {
    fn name(&self) -> &'static str {
        "badge"
    }

    fn wraps(&self) -> bool {
        true
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BadgedWidget { kind: self.clone(), badge: None })
    }
}

struct BadgedWidget {
    kind: BadgedKind,
    /// The count set in type, when it shows.
    badge: Option<Arc<Laid>>,
}

impl AnyWidget for BadgedWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<BadgedKind>()
            && *kind != self.kind
        {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.badge = (self.kind.count > 0).then(|| lay_out(cx, self.kind.count));
        let taken = self.badge.as_ref().map_or(0.0, |count| GAP + width(count));
        let inner = Constraints {
            min: Size::new((room.min.width - taken).max(0.0), room.min.height),
            max: Size::new((room.max.width - taken).max(0.0), room.max.height),
        };
        let child = cx.measure(0, inner);
        let height = if self.badge.is_some() { child.height.max(HEIGHT) } else { child.height };
        cx.place(0, Point::new(0.0, (height - child.height) / 2.0), child);
        room.fit(Size::new(child.width + taken, height))
    }

    fn baseline(&self) -> Option<f64> {
        None
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let Some(count) = &self.badge else { return };
        let bounds = cx.bounds();
        let width = width(count);
        let start = bounds.width() - width;
        paint(cx, painter, count, from_start(bounds, cx.direction(), start, width), bounds);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if self.kind.count == 0 {
            return;
        }
        node.set_role(Role::Label);
        node.set_badge_words(spoken(self.kind.count, self.kind.label.as_ref()));
    }
}

/// Room at each end of a badge's words.
const WORDS_PADDING: f64 = 8.0;

/// What a badge of words says of what it stands by, which colors it. The
/// words say it too, since a color is not seen by everyone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeTone {
    /// A remark beside something, such as "today".
    #[default]
    Muted,
    /// What should be seen first, in the theme's accent.
    Highlighted,
    /// Success, in [`Token::Ok`].
    Ok,
    /// Caution, in [`Token::Warn`].
    Warning,
    /// Failure or danger, in [`Token::Bad`].
    Danger,
}

/// A few words in a pill, as `badge(words)` makes them.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    words: Text,
    tone: BadgeTone,
    /// Where the app's code made it.
    made: MadeAt,
}

/// A small round label, such as "today" or "gold frame", muted until
/// [`Badge::tone`] says another tone. It only says something: it takes no
/// press and no focus. For a count at the end of a row or a button there is
/// `.badge(count)`.
#[track_caller]
pub fn badge(words: impl Into<Text>) -> Badge {
    Badge { words: words.into(), tone: BadgeTone::default(), made: MadeAt::here() }
}

impl Badge {
    /// Colors it as `tone` says.
    #[must_use]
    pub fn tone(mut self, tone: BadgeTone) -> Badge {
        self.tone = tone;
        self
    }
}

impl<C> IntoElement<C> for Badge {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false).made(made)
    }
}

impl ElementKind for Badge {
    fn name(&self) -> &'static str {
        "badge of words"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BadgeWidget { kind: self.clone(), text: None, height: 0.0 })
    }
}

struct BadgeWidget {
    kind: Badge,
    text: Option<Arc<Laid>>,
    /// How high the pill is.
    height: f64,
}

impl BadgeWidget {
    /// How far `text` is below the pill's top.
    fn text_top(&self, text: &Laid) -> f64 {
        ((self.height - text.size().height) / 2.0).round()
    }
}

impl AnyWidget for BadgeWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<Badge>() else { return };
        let worded = kind.words != self.kind.words;
        let toned = kind.tone != self.kind.tone;
        self.kind = kind.clone();
        if worded {
            cx.relayout();
            cx.accessibility_changed();
        } else if toned {
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let style = TextStyle::body().size(COUNT_SIZE).weight(Weight::Bold);
        let available = room.max.width.is_finite();
        let available = available.then(|| (room.max.width - 2.0 * WORDS_PADDING).max(0.0));
        let laid = cx.line(&cx.env().text(&self.kind.words), &style, available);
        let height = (laid.size().height + 2.0).max(HEIGHT);
        let width = (laid.size().width + 2.0 * WORDS_PADDING).max(height);
        self.text = Some(laid);
        let size = room.fit(Size::new(width, height));
        self.height = size.height;
        size
    }

    fn baseline(&self) -> Option<f64> {
        self.text.as_ref().map(|text| self.text_top(text) + text.first_baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(text) = &self.text else { return };
        let bounds = cx.bounds();
        let (ground, edge, ink) = match self.kind.tone {
            BadgeTone::Muted => (Token::Sunken, Token::Border, Token::Muted),
            BadgeTone::Highlighted => (Token::Accent, Token::Accent, Token::OnAccent),
            BadgeTone::Ok => (Token::OkSoft, Token::Ok, Token::Text),
            BadgeTone::Warning => (Token::WarnSoft, Token::Warn, Token::Text),
            BadgeTone::Danger => (Token::BadSoft, Token::Bad, Token::Text),
        };
        let radius = bounds.height() / 2.0;
        painter.fill(&RoundedRect::new(bounds, radius), cx.color(ground));
        let line = 1.0 + f64::from(cx.high_contrast());
        let outline = RoundedRect::new(bounds.inset(line / 2.0), radius);
        painter.stroke(&outline, cx.color(edge), &StrokeStyle::new(line));
        let size = text.size();
        let at = Point::new(
            bounds.left() + ((bounds.width() - size.width) / 2.0).round(),
            bounds.top() + self.text_top(text),
        );
        text.paint(painter, at, cx.color(ink), Antialias::Gray);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Label);
        node.set_name(self.kind.words.clone());
    }
}
