// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the parts of the view of earlier versions stand: its bar at the
//! top, the document as it is and as it was side by side, and the time line
//! with its legend and the buttons at the foot. Where the window has no room
//! for two documents, the version shows alone. Where the legend has none
//! beside the buttons it stands over them, and it goes before the document
//! gets too low to read.

use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The least width that shows two documents, in logical pixels.
const BOTH: f64 = 640.0;

/// The least height that shows a document, with the words over it.
const READABLE: f64 = 120.0;

/// What is left free beside the documents, above and under them, and between
/// them.
const BESIDE: f64 = 14.0;
const ABOVE: f64 = 12.0;

/// The gap between a document and the words over it.
const HEAD_GAP: f64 = 6.0;

/// The corners and the border around a document.
const CORNER: f64 = 4.0;
const BORDER: f64 = 1.0;

/// What is left free around the time line and the buttons, and between them.
const FOOT_BESIDE: f64 = 16.0;
const FOOT_ABOVE: f64 = 9.0;
const FOOT_UNDER: f64 = 11.0;

/// The least gap between the legend and the buttons beside it.
const FOOT_GAP: f64 = 16.0;

/// The gap between the bar's commands and what it tells.
const BAR_GAP: f64 = 12.0;

/// What the view consists of. Each document has the words over it first.
pub(super) struct Parts<C> {
    pub(super) bar: Element<C>,
    pub(super) tells: Element<C>,
    pub(super) now: [Element<C>; 2],
    pub(super) then: [Element<C>; 2],
    pub(super) line: Element<C>,
    pub(super) legend: Element<C>,
    pub(super) buttons: Element<C>,
}

/// The parts' places among the widget's children, which is the order Tab
/// goes in.
const THE_BAR: usize = 0;
const WHAT_IT_TELLS: usize = 1;
const NOW: [usize; 2] = [2, 3];
const THEN: [usize; 2] = [4, 5];
const THE_LINE: usize = 6;
const THE_LEGEND: usize = 7;
const THE_BUTTONS: usize = 8;

/// The element of the view's `parts`.
pub(super) fn frame<C>(parts: Parts<C>) -> Element<C> {
    let ([now_head, now], [then_head, then]) = (parts.now, parts.then);
    let mut children = vec![parts.bar, parts.tells, now_head, now, then_head, then];
    children.extend([parts.line, parts.legend, parts.buttons]);
    Element::new(Kind::Widget(Rc::new(FrameKind)), children, false)
}

#[derive(Clone, Copy)]
struct FrameKind;

impl ElementKind for FrameKind {
    fn name(&self) -> &'static str {
        "earlier_versions"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Frame::default())
    }
}

#[derive(Default)]
struct Frame {
    /// Whether the document as it is shows beside the version.
    both: bool,
    /// Where the bar ends and the foot begins.
    bar: f64,
    foot: f64,
}

/// Up to `size`.
fn within(width: f64, height: f64) -> Constraints {
    Constraints::loose(Size::new(width.max(0.0), height.max(0.0)))
}

/// `width` exactly and up to `height`.
fn wide(width: f64, height: f64) -> Constraints {
    let width = width.max(0.0);
    Constraints { min: Size::new(width, 0.0), max: Size::new(width, height.max(0.0)) }
}

impl Frame {
    /// The document with the words over it, `parts`, in a column of `width`
    /// from `left` between the bar and the foot.
    fn lay_out_half(&self, cx: &mut LayoutCx<'_>, parts: [usize; 2], left: f64, width: f64) {
        let [head, document] = parts;
        let top = self.bar + ABOVE;
        let room = self.foot - ABOVE - top;
        let words = cx.measure(head, wide(width, room));
        cx.place(head, Point::new(left, top), words);
        let taken = words.height + HEAD_GAP + BORDER;
        let size = Size::new((width - 2.0 * BORDER).max(0.0), (room - taken - BORDER).max(0.0));
        cx.measure(document, Constraints::tight(size));
        cx.place(document, Point::new(left + BORDER, top + taken), size);
    }

    /// The time line, the legend and the buttons, at the end of `size`.
    fn lay_out_foot(&mut self, cx: &mut LayoutCx<'_>, size: Size) {
        let Size { width, height } = size;
        let inner = width - 2.0 * FOOT_BESIDE;
        let line = cx.measure(THE_LINE, wide(inner, height));
        let buttons = cx.measure(THE_BUTTONS, within(inner, height));
        let left = inner - buttons.width - FOOT_GAP;
        let over = left < buttons.width;
        let legend = cx.measure(THE_LEGEND, within(if over { inner } else { left }, height));
        let taken = FOOT_ABOVE + line.height + FOOT_ABOVE + FOOT_UNDER;
        let with_legend = if over {
            legend.height + FOOT_ABOVE + buttons.height
        } else {
            legend.height.max(buttons.height)
        };
        let has_legend = height - self.bar - taken - with_legend >= READABLE;
        let row = if has_legend { with_legend } else { buttons.height };
        self.foot = (height - taken - row).max(self.bar);
        cx.place(THE_LINE, Point::new(FOOT_BESIDE, self.foot + FOOT_ABOVE), line);
        let top = self.foot + 2.0 * FOOT_ABOVE + line.height;
        let middle = |part: Size| if over { 0.0 } else { ((row - part.height) / 2.0).round() };
        if has_legend {
            cx.place(THE_LEGEND, Point::new(FOOT_BESIDE, top + middle(legend)), legend);
        }
        let under = if over { row - buttons.height } else { middle(buttons) };
        let right = width - FOOT_BESIDE - buttons.width;
        cx.place(THE_BUTTONS, Point::new(right, top + under), buttons);
    }
}

impl AnyWidget for Frame {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(room.max);
        let Size { width, height } = size;
        let commands = cx.measure(THE_BAR, within(width, height));
        let left = commands.width + BAR_GAP;
        let tells = cx.measure(WHAT_IT_TELLS, within(width - left - BESIDE, commands.height));
        self.bar = commands.height + 1.0;
        cx.place(THE_BAR, Point::new(0.0, 0.0), commands);
        let top = ((commands.height - tells.height) / 2.0).round();
        cx.place(WHAT_IT_TELLS, Point::new(left, top), tells);

        self.lay_out_foot(cx, size);

        self.both = width >= BOTH;
        let across = width - 2.0 * BESIDE;
        if self.both {
            let half = ((across - BESIDE) / 2.0).floor();
            self.lay_out_half(cx, NOW, BESIDE, half);
            self.lay_out_half(cx, THEN, width - BESIDE - half, half);
        } else {
            self.lay_out_half(cx, THEN, BESIDE, across);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let across = |top: f64, bottom: f64| {
            let size = Size::new(bounds.width(), (bottom - top).max(0.0));
            Rect::new(Point::new(bounds.left(), bounds.top() + top), size)
        };
        painter.fill(&across(0.0, self.bar), cx.color(Token::Pane));
        painter.fill(&across(self.bar, self.foot), cx.color(Token::Sunken));
        painter.fill(&across(self.foot, bounds.height()), cx.color(Token::Pane));
        for edge in [self.bar - 1.0, self.foot] {
            painter.fill(&across(edge, edge + 1.0), cx.color(Token::AreaBorder));
        }
        let now = self.both.then_some((NOW[1], Token::AreaBorder));
        for (document, border) in now.into_iter().chain([(THEN[1], Token::Accent)]) {
            let Some(place) = cx.child_place(document) else { continue };
            let outline = RoundedRect::new(place.inset(-BORDER / 2.0), CORNER);
            painter.fill(&outline, cx.color(Token::Background));
            painter.clip(&outline, |painter| cx.paint_child(document, painter));
            painter.stroke(&outline, cx.color(border), &StrokeStyle::new(BORDER));
        }
        let heads = self.both.then_some(NOW[0]).into_iter().chain([THEN[0]]);
        for part in heads.chain([THE_BAR, WHAT_IT_TELLS, THE_LINE, THE_LEGEND, THE_BUTTONS]) {
            cx.paint_child(part, painter);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
