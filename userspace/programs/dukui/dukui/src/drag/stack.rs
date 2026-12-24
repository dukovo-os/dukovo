// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `drag_stack(pictures)`: what several things look like in one hand, for
//! a `.drag_preview` (section 16.4 of the design): their pictures in a
//! pile, the first in front and the next two behind it, each a little
//! lower and toward the end. The host draws how many there are at the
//! preview's corner, so a pile of three stands for any larger number.

use std::rc::Rc;

use crate::access;
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// How many pictures the pile shows.
const MOST: usize = 3;

/// How far each picture is from the one in front of it, in logical pixels.
const STEP: Point = Point::new(7.0, 5.0);

/// The pictures of what is dragged, in a pile with the first in front: up
/// to three of them, as more would not tell the person more. An empty pile
/// takes no room.
///
/// ```
/// # use dukui::prelude::*;
/// use dukui::drag::drag_stack;
///
/// fn in_hand(names: &Keys<String>) -> Element<()> {
///     drag_stack(names.iter().map(|name| text(name.clone())))
/// }
/// ```
#[track_caller]
pub fn drag_stack<C, E>(pictures: impl IntoIterator<Item = E>) -> Element<C>
where
    E: IntoElement<C>,
{
    let pictures = pictures.into_iter().take(MOST).map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(StackKind)), pictures, false)
}

struct StackKind;

impl ElementKind for StackKind {
    fn name(&self) -> &'static str {
        "drag_stack"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Stack)
    }
}

struct Stack;

impl AnyWidget for Stack {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let mut taken = Size::default();
        for index in 0..cx.len() {
            let size = cx.measure(index, room.loosen());
            let back = f64::from(u32::try_from(index).unwrap_or(u32::MAX));
            let origin = Point::new(back * STEP.x, back * STEP.y);
            cx.place(index, origin, size);
            taken.width = taken.width.max(origin.x + size.width);
            taken.height = taken.height.max(origin.y + size.height);
        }
        room.fit(taken)
    }

    /// The last is the farthest back, so it is drawn first.
    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        for index in (0..cx.len()).rev() {
            cx.paint_child(index, painter);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
