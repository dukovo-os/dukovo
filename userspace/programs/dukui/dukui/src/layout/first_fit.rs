// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `first_fit(versions)`: the first of several versions of a part that has
//! room, as a tool bar whose buttons lose their words, or some of whose parts
//! leave, in a narrow window. How long words are depends on the language and
//! the size of text, so a width that the app compares the window's with is
//! right for some people only.

use std::rc::Rc;

use super::{Point, Size};
use crate::IntoElement;
use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Shows the first of `versions` whose words and controls have room by their own width, across the
/// whole width that there is; the last one where none has. The versions go from the one that says
/// the most to the one that needs the least room.
///
/// All of them are described, so they are of a few parts each, as the tools of a window are. What
/// changes with the room by its width alone, as the number of columns, is for
/// [`responsive`](crate::responsive).
#[track_caller]
pub fn first_fit<C, E: IntoElement<C>>(versions: impl IntoIterator<Item = E>) -> Element<C> {
    let versions = versions.into_iter().map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(FirstFitKind)), versions, false)
}

struct FirstFitKind;

impl ElementKind for FirstFitKind {
    fn name(&self) -> &'static str {
        "first_fit"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FirstFit)
    }
}

struct FirstFit;

impl AnyWidget for FirstFit {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let Some(last) = cx.len().checked_sub(1) else { return room.fit(Size::default()) };
        let width = room.max.width;
        let free = Constraints::loose(Size::new(f64::INFINITY, room.max.height));
        let fits = |at: &usize| cx.measure(*at, free).width <= width;
        let at = (0..last).find(fits).unwrap_or(last);
        let across = if width.is_finite() { width } else { room.min.width };
        let least = Size::new(across, room.min.height);
        // A child that is not placed does not show.
        let size = cx.measure(at, Constraints { min: least, max: room.max });
        cx.place(at, Point::new(0.0, 0.0), size);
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
