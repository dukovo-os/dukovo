// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A strip of choices that is a combo box where its choices don't fit side
//! by side. The layout holds both and places one: what it doesn't place
//! takes no keys and isn't read. When the wrong one shows, compare the room
//! that the strip's parent gives with the strip's own width.

use std::rc::Rc;

use super::combo::ComboKind;
use crate::access;
use crate::command::label_message;
use crate::element::{Act, Element, ElementKind, Kind};
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// `strip` where it fits, and `combo` elsewhere.
pub(super) fn fitting<C>(strip: Element<C>, combo: ComboKind) -> Element<C> {
    let kind = FittingKind { shown: combo.shown.clone() };
    let combo = Element::new(Kind::Widget(Rc::new(combo)), Vec::new(), false);
    Element::new(Kind::Widget(Rc::new(kind)), vec![strip, combo], false)
}

struct FittingKind {
    /// The command made for the value that shows, which a form's label
    /// reads.
    shown: Act,
}

impl ElementKind for FittingKind {
    fn name(&self) -> &'static str {
        "choice that fits"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FittingWidget)
    }
}

struct FittingWidget;

impl AnyWidget for FittingWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let own = Size::new(f64::INFINITY, room.max.height);
        let fits = cx.measure(0, Constraints::loose(own)).width <= room.max.width;
        let shows = usize::from(!fits);
        let size = cx.measure(shows, room);
        cx.place(shows, Point::new(0.0, 0.0), size);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
