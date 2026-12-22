// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `status_bar![..]`: a row of text and small controls along the foot of
//! a window (section 12 of the design).
//!
//! The bar is a row that gives each item its own length, with a line
//! between neighbors, on the ground of the command areas. `spacer()` among
//! the items pushes the ones after it to the end. The bar announces
//! nothing on its own: a screen reader reads it as `StatusBar`, a landmark
//! it can move to, and an item that changes says so itself.

use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_tokens::Token;

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Arrangement, Length, arrange};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Room between the bar's edge and its items, across and down.
const PADDING: Size = Size::new(10.0, 3.0);

/// Room between an item and the line that separates it from the next.
const GAP: f64 = 10.0;

/// The bar around `items`, as `status_bar![..]` makes it.
#[doc(hidden)]
#[track_caller]
pub fn status_bar_of<C>(items: impl IntoIterator<Item = Element<C>>) -> Element<C> {
    let mut parts = Vec::new();
    for item in items {
        // An empty item draws nothing, so it takes no line of its own.
        if matches!(item.node.kind, Kind::Empty) {
            continue;
        }
        if !parts.is_empty() && !is_spacer(&item) && !after_spacer(&parts) {
            parts.push(Element::new(Kind::Widget(Rc::new(DividerKind)), Vec::new(), false));
        }
        parts.push(item);
    }
    let row = arrange(Arrangement::Row, parts).spacing(GAP).width(Length::Fill);
    Element::new(Kind::Widget(Rc::new(StatusBarKind)), vec![row], false)
}

/// Whether `item` is a `spacer()`, which takes the room that is left.
fn is_spacer<C>(item: &Element<C>) -> bool {
    item.node.kind.name() == crate::layout::SPACER
}

/// Whether the last of `parts` is a spacer, which the next item needs no
/// line after.
fn after_spacer<C>(parts: &[Element<C>]) -> bool {
    parts.last().is_some_and(is_spacer)
}

/// A row of the items given along the foot of a window, with a line
/// between neighbors.
#[macro_export]
macro_rules! status_bar {
    ($($item:expr),* $(,)?) => {
        $crate::__private::status_bar_of([$($crate::IntoElement::into_element($item)),*])
    };
}

#[derive(Clone, Copy)]
struct StatusBarKind;

impl ElementKind for StatusBarKind {
    fn name(&self) -> &'static str {
        "status bar"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(StatusBarWidget)
    }
}

struct StatusBarWidget;

impl AnyWidget for StatusBarWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 320.0 };
        let inner = Size::new((width - 2.0 * PADDING.width).max(0.0), f64::INFINITY);
        let items = cx.measure(0, Constraints { min: Size::new(inner.width, 0.0), max: inner });
        let least = cx.token_size("control-size.row") + 2.0 * PADDING.height;
        let height = least.max(items.height + 2.0 * PADDING.height);
        cx.place(0, Point::new(PADDING.width, (height - items.height) / 2.0), items);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Area));
        let line = Rect::new(bounds.origin, Size::new(bounds.width(), 1.0));
        painter.fill(&line, cx.color(Token::AreaBorder));
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::StatusBar);
    }
}

#[derive(Clone, Copy)]
struct DividerKind;

impl ElementKind for DividerKind {
    fn name(&self) -> &'static str {
        "status divider"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(DividerWidget)
    }
}

/// The line between two items: one pixel wide and as tall as its row.
struct DividerWidget;

impl AnyWidget for DividerWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = cx.token_size("control-size.row");
        room.fit(Size::new(1.0, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(Token::AreaBorder));
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
