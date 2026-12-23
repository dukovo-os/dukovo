// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a drag says at the pointer beside the picture of what is dragged
//! (section 16.4 of the design): how many things are in hand, in a pill
//! on the picture's corner, and under it the caption, what a drop here
//! does, with the key that would do another thing after it ("Move to
//! Receipts  Ctrl to copy").
//!
//! Both are elements the host makes for what the target's `.drop_words`
//! says, and lays out in window trees of their own over the window
//! (`window_tree/preview.rs`), where their places are chosen too.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::RoundedRect;
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use crate::access;
use crate::controls::badge;
use crate::controls::look::two_stops;
use crate::controls::{Mark, text};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Point, Rect, Size};
use crate::render::{Painter, StrokeStyle};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;

/// The caption's room around its words, across and down.
const PAD: Size = Size::new(8.0, 2.0);

/// The room between what a drop does and the key that changes it.
const APART: f64 = 8.0;

/// The corners of the caption.
const RADIUS: f64 = 3.0;

/// How tall the pill of the count is.
const PILL: f64 = 20.0;

/// The pill's room beside a count of several digits.
const PILL_PAD: f64 = 6.0;

/// How wide the pill's outline is, which sets it off from any picture.
const OUTLINE: f64 = 1.5;

/// The words `does`, with the part `strong` of them heavier, on the
/// caption's ground, and `hint` after them, fainter.
pub(crate) fn caption(does: &str, strong: Option<Range<usize>>, hint: Option<&str>) -> Element<()> {
    let words = text(does.to_owned()).style(TextStyle::caption()).single_line();
    let words = words.marked(strong, Mark::Strong).into_element();
    let hint = hint.map(|hint| text(hint.to_owned()).caption().single_line().into_element());
    let children = std::iter::once(words).chain(hint).collect();
    Element::new(Kind::Widget(Rc::new(CaptionKind)), children, false)
}

struct CaptionKind;

impl ElementKind for CaptionKind {
    fn name(&self) -> &'static str {
        "drag_caption"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Caption)
    }
}

struct Caption;

impl AnyWidget for Caption {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let widest = (room.max.width - 2.0 * PAD.width).max(0.0);
        // The hint keeps its room, and the words are cut to what is left.
        let apart = if cx.len() > 1 { APART } else { 0.0 };
        let loose = |width: f64| Constraints::loose(Size::new(width.max(0.0), f64::INFINITY));
        let hint = (cx.len() > 1).then(|| cx.measure(1, loose(widest)));
        let after = hint.map_or(0.0, |hint| hint.width + apart);
        let words = cx.measure(0, loose(widest - after));
        let size =
            Size::new(words.width + after + 2.0 * PAD.width, words.height + 2.0 * PAD.height);
        let from_start = |start: f64, width: f64| match cx.inherited.direction {
            Direction::LeftToRight => start,
            Direction::RightToLeft => size.width - start - width,
        };
        let words_at = from_start(PAD.width, words.width);
        let hint_at =
            hint.map(|hint| (from_start(PAD.width + words.width + apart, hint.width), hint));
        cx.place(0, Point::new(words_at, PAD.height), words);
        if let Some((start, hint)) = hint_at {
            cx.place(1, Point::new(start, PAD.height), hint);
        }
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let (top, bottom) = (cx.color_named("tooltip.fill.1"), cx.color_named("tooltip.fill.2"));
        painter.fill(&rounded(bounds), two_stops(&bounds, top, bottom));
        painter.stroke(
            &rounded(bounds.inset(0.5)),
            cx.color(Token::Control),
            &StrokeStyle::new(1.0),
        );
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

fn rounded(bounds: Rect) -> RoundedRect {
    RoundedRect::new(bounds, RADIUS)
}

/// How many things are in hand, `count`, in a pill with an outline.
pub(crate) fn how_many(count: usize) -> Element<()> {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    Element::new(Kind::Widget(Rc::new(PillKind { count })), Vec::new(), false)
}

struct PillKind {
    count: u32,
}

impl ElementKind for PillKind {
    fn name(&self) -> &'static str {
        "drag_count"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Pill { count: self.count, laid: None })
    }
}

struct Pill {
    count: u32,
    laid: Option<Arc<Laid>>,
}

impl AnyWidget for Pill {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let style = TextStyle::caption().weight(Weight::Bold);
        let count = cx.line(&cx.env().text(&badge::words(self.count)), &style, None);
        // Never narrower than it is tall, so one digit is in a circle.
        let width = (count.size().width + 2.0 * PILL_PAD).max(PILL);
        self.laid = Some(count);
        room.fit(Size::new(width, PILL))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(count) = &self.laid else { return };
        let bounds = cx.bounds();
        let ink = cx.color_named("badge.text");
        painter.fill(&RoundedRect::new(bounds.outset(OUTLINE), PILL / 2.0 + OUTLINE), ink);
        painter.fill(&RoundedRect::new(bounds, PILL / 2.0), cx.color_named("badge.fill"));
        let size = count.size();
        let at = Point::new(
            bounds.left() + ((bounds.width() - size.width) / 2.0).round(),
            bounds.top() + ((bounds.height() - size.height) / 2.0).round(),
        );
        count.paint(painter, at, ink, Antialias::Gray);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
