// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The content of the browser's scroll: the columns, then their handles,
//! laid from the start. The layout gives each column the width the person
//! or the app chose and the last one the room left, and tells the scroll
//! what to bring into sight.

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Point, Size};

use super::column::ColumnKind;
use super::handle::HandleKind;
use super::{GRAB, LINE, LINE_IN_GRAB, Shared, Spec, State};
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The strip of `contents`, one for each of `specs`.
pub(super) fn element<C>(
    shared: Rc<Shared>,
    specs: Rc<[Spec]>,
    contents: Vec<Element<C>>,
) -> Element<C> {
    let mut children = Vec::with_capacity(contents.len() * 2);
    for (spec, content) in specs.iter().zip(contents) {
        let kind = ColumnKind { label: spec.label.clone() };
        let column = Element::new(Kind::Widget(Rc::new(kind)), vec![content], false);
        children.push(column.key((false, spec.key.clone())));
    }
    for (index, spec) in specs.iter().enumerate() {
        let kind = HandleKind { shared: Rc::clone(&shared), specs: Rc::clone(&specs), index };
        let handle = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false);
        children.push(handle.key((true, spec.key.clone())));
    }
    let kind = StripKind { shared, specs };
    Element::new(Kind::Widget(Rc::new(kind)), children, false)
}

#[derive(Clone)]
struct StripKind {
    shared: Rc<Shared>,
    specs: Rc<[Spec]>,
}

impl ElementKind for StripKind {
    fn name(&self) -> &'static str {
        "column_browser"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(StripWidget { kind: self.clone() })
    }
}

struct StripWidget {
    kind: StripKind,
}

/// The width of each column in a room `room` wide, and the least the last
/// one has: the width chosen for it, else its `.width(..)`, never under its
/// least, and for the last no less than what the others leave of the room.
fn widths(room: f64, specs: &[Spec], state: &State) -> (Vec<f64>, f64) {
    let mut widths: Vec<f64> = specs
        .iter()
        .map(|spec| state.chosen.get(&spec.key).copied().unwrap_or(spec.width).max(spec.least))
        .collect();
    let mut fill = 0.0;
    if let (Some((last, before)), Some(spec)) = (widths.split_last_mut(), specs.last()) {
        let taken: f64 = before.iter().map(|width| width + LINE).sum();
        fill = (room - taken - LINE).max(spec.least);
        *last = last.max(fill);
    }
    (widths, fill)
}

impl StripWidget {
    /// Keeps what this layout gave, and asks the scroll to show a column
    /// added at the end, or the end of one a key moved.
    fn keep(&self, specs: &[Spec], widths: Vec<f64>, fill: f64) {
        let shared = &self.kind.shared;
        let state = &mut *shared.state.borrow_mut();
        let mut spans = Vec::with_capacity(widths.len());
        let mut start = 0.0;
        for width in &widths {
            spans.push((start, start + width + LINE));
            start += width + LINE;
        }
        let added = specs
            .last()
            .is_some_and(|last| !state.keys.is_empty() && !state.keys.contains(&last.key));
        if added && let Some(&(from, to)) = spans.last() {
            shared.follow.want(from, to);
        }
        if let Some(&(_, end)) = state.moved.take().and_then(|column| spans.get(column)) {
            shared.follow.want(end - GRAB, end);
        }
        shared.follow.set_spans(spans);
        state.keys = specs.iter().map(|spec| spec.key.clone()).collect();
        // A column that leaves takes its handle, which no release reaches.
        if state.held.as_ref().is_some_and(|(column, _)| !state.keys.contains(column)) {
            state.held = None;
        }
        state.laid = widths;
        state.fill = fill;
    }
}

impl AnyWidget for StripWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<StripKind>() else { return };
        if kind.specs != self.kind.specs {
            cx.relayout();
        }
        // The new view's handles and scroll read what this browser has.
        if !Rc::ptr_eq(&kind.shared, &self.kind.shared) {
            kind.shared.state.swap(&self.kind.shared.state);
            kind.shared.follow.take_from(&self.kind.shared.follow);
        }
        self.kind = kind.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let specs = Rc::clone(&self.kind.specs);
        let count = specs.len();
        // The scroll that follows the strip has it at least as wide as the
        // view.
        let (widths, fill) = widths(room.min.width, &specs, &self.kind.shared.state.borrow());
        let height = if room.max.height.is_finite() { room.max.height } else { 0.0 };
        let mut tallest = height;
        let mut sizes = Vec::with_capacity(count);
        for (index, width) in widths.iter().enumerate() {
            let fit = Constraints {
                min: Size::new(*width, height),
                max: Size::new(*width, room.max.height),
            };
            let size = cx.measure(index, fit);
            tallest = tallest.max(size.height);
            sizes.push(size);
        }
        let mut x = 0.0;
        let mut ends = Vec::with_capacity(count);
        for (index, size) in sizes.iter().enumerate() {
            cx.place(index, Point::new(x, 0.0), Size::new(size.width, tallest));
            x += widths[index] + LINE;
            ends.push(x);
        }
        for (index, end) in ends.iter().enumerate() {
            // A strip lies over its line; the last one's stays inside the
            // browser.
            let left = (end - LINE - LINE_IN_GRAB).min(x - GRAB).max(0.0);
            let strip = Size::new(GRAB, tallest);
            cx.measure(count + index, Constraints::tight(strip));
            cx.place(count + index, Point::new(left, 0.0), strip);
        }
        self.keep(&specs, widths, fill);
        let held = self.kind.shared.state.borrow().held.as_ref().map_or(0.0, |(_, width)| *width);
        room.fit(Size::new(x.max(held), tallest))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut crate::render::Painter<'_>) {
        cx.paint_children(painter);
    }

    fn columns(&self) -> Option<usize> {
        Some(self.kind.specs.len())
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
    }
}
