// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Children drawn on top of each other (section 11.5 of the design):
//! `stack!`, whose children take one size, the largest any of them asks
//! for; and `.overlay(element, anchor)`, which pins a small element to a
//! corner of another without changing its size.
//!
//! [`Layers`] is also the widget of the nodes that draw nothing of their
//! own: an empty element, a spacer, and a part, whose view the window's
//! tree holds as its one child.

use std::any::Any;

use crate::access;
use crate::element::ElementKind;
use crate::layout::{Align, Anchor, Point, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Children on top of each other, each the size of the largest unless it
/// says where it sits with `.align_self(..)`, or the stack says with
/// `.align(..)`.
pub(crate) struct Layers;

impl AnyWidget for Layers {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let align = cx.align(Align::Stretch);
        let aligns: Vec<Align> =
            (0..cx.len()).map(|index| cx.child(index).align_self.unwrap_or(align)).collect();
        // A child that aligns takes its own size, however tight the room.
        let sizes: Vec<Size> = aligns
            .iter()
            .enumerate()
            .map(|(index, align)| {
                let own = if *align == Align::Stretch { room } else { room.loosen() };
                cx.measure(index, own)
            })
            .collect();
        let largest = sizes.iter().fold(Size::default(), |most, size| {
            Size::new(most.width.max(size.width), most.height.max(size.height))
        });
        let size = room.grow(largest);
        for (index, (own, align)) in sizes.into_iter().zip(aligns).enumerate() {
            match align {
                // What a view leaves out takes no press from what is under
                // it.
                _ if cx.is_nothing(index) => {
                    cx.place(index, Point::new(0.0, 0.0), Size::default());
                }
                Align::Stretch => cx.place(index, Point::new(0.0, 0.0), size),
                other => {
                    let origin = Point::new(
                        other.offset(size.width, own.width),
                        other.offset(size.height, own.height),
                    );
                    cx.place(index, origin, own);
                }
            }
        }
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

/// The node `.overlay(..)` makes: the element, then what is pinned to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OverlayKind {
    pub(crate) anchor: Anchor,
}

impl ElementKind for OverlayKind {
    fn name(&self) -> &'static str {
        "overlay"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Overlay { anchor: self.anchor })
    }
}

struct Overlay {
    anchor: Anchor,
}

impl AnyWidget for Overlay {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<OverlayKind>()
            && kind.anchor != self.anchor
        {
            self.anchor = kind.anchor;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let base = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), base);
        let over = cx.measure(1, Constraints::loose(base));
        let (across, down) = self.anchor.aligns();
        let origin = Point::new(
            across.offset(base.width, over.width),
            down.offset(base.height, over.height),
        );
        cx.place(1, origin, over);
        base
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
