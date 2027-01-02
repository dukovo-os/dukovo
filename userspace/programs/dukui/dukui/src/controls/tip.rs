// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tip that a control shows beside itself on a surface of its own, for
//! what it says at the moment: a slider's value while its thumb moves
//! (section 12 of the design), why a key's field takes no key.
//!
//! It is drawn as a tooltip is, on the tooltip's tokens, but it is no
//! tooltip to the screen reader: the control says itself what it holds, so
//! the tip has no node of its own and describes nothing.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use crate::access;
use crate::controls::look::tip_ground;
use crate::element::{Element, ElementKind, Kind, Node};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::floating::paint_shadow;

/// The room around the words, across and down, and the corner's radius, as
/// the tooltip's.
const ROOM: (f64, f64) = (11.0, 4.0);
const RADIUS: f64 = 5.0;

/// The widest its lines are.
const LINE: f64 = 240.0;

/// The content of a tip that says `words`.
pub(super) fn tip(words: Text) -> Rc<Node> {
    Element::<()>::new(Kind::Widget(Rc::new(Tip { words })), Vec::new(), false).node
}

#[derive(Clone, PartialEq)]
pub(super) struct Tip {
    pub(super) words: Text,
}

impl ElementKind for Tip {
    fn name(&self) -> &'static str {
        "tip"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TipWidget { tip: self.clone(), laid: None })
    }
}

struct TipWidget {
    tip: Tip,
    laid: Option<Arc<Laid>>,
}

impl AnyWidget for TipWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(tip) = element.downcast_ref::<Tip>() else { return };
        if *tip != self.tip {
            self.tip = tip.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.env().text(&self.tip.words);
        let style = TextStyle::body();
        let one = cx.line(&words, &style, None);
        let laid = if one.size().width > LINE { cx.lines(&words, &style, LINE) } else { one };
        let size = Size::new(laid.size().width + 2.0 * ROOM.0, laid.size().height + 2.0 * ROOM.1);
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        paint_shadow(cx, painter, bounds, RADIUS);
        tip_ground(cx, painter, bounds, RADIUS);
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
