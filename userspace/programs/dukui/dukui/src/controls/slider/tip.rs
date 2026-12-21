// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tip over a slider's thumb that shows its value while the thumb is
//! dragged or moved by keys (section 12 of the design).
//!
//! It is drawn as a tooltip is, on the tooltip's tokens, but it is no
//! tooltip to the screen reader: the slider already reads its value, so
//! the tip has no node of its own and describes nothing.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use crate::access;
use crate::controls::look::two_stops;
use crate::element::{Element, ElementKind, Kind, Node};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The room around the words, across and down, and the corner's radius, as
/// the tooltip's.
const ROOM: (f64, f64) = (11.0, 4.0);
const RADIUS: f64 = 5.0;

/// The content of a value tip: `words`, the value as the slider says it.
pub(super) fn value_tip(words: Text) -> Rc<Node> {
    Element::<()>::new(Kind::Widget(Rc::new(ValueTip { words })), Vec::new(), false).node
}

#[derive(Clone, PartialEq)]
pub(super) struct ValueTip {
    pub(super) words: Text,
}

impl ElementKind for ValueTip {
    fn name(&self) -> &'static str {
        "slider value tip"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TipWidget { tip: self.clone(), laid: None })
    }
}

struct TipWidget {
    tip: ValueTip,
    laid: Option<Arc<Laid>>,
}

impl AnyWidget for TipWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(tip) = element.downcast_ref::<ValueTip>() else { return };
        if *tip != self.tip {
            self.tip = tip.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.env().text(&self.tip.words);
        let laid = cx.line(&words, &TextStyle::body(), None);
        let size = Size::new(laid.size().width + 2.0 * ROOM.0, laid.size().height + 2.0 * ROOM.1);
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let fill =
            two_stops(&bounds, cx.color_named("tooltip.fill.1"), cx.color_named("tooltip.fill.2"));
        painter.fill(&RoundedRect::new(bounds, RADIUS), fill);
        painter.stroke(
            &RoundedRect::new(bounds.inset(0.5), RADIUS),
            cx.color(Token::Control),
            &StrokeStyle::new(1.0),
        );
        if let Some(laid) = &self.laid {
            let at = Point::new(bounds.left() + ROOM.0, bounds.top() + ROOM.1);
            laid.paint(painter, at, cx.color(Token::Text), Antialias::Gray);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
