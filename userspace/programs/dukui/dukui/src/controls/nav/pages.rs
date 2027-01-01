// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of pages: a navigation pane beside the page it shows, and in a
//! narrow window a list above it (`nav_pane(..).beside(page)`).
//!
//! The layout holds the pane, the list and the page, and lays out the pane
//! or the list: what a layout doesn't place takes no keys and isn't read.
//! The page is a scroll named by its row, so another page is another scroll,
//! which begins at its top; one that fills its room (`beside_filling`) is
//! the element itself. When a page has the wrong room, look at `least`,
//! what the window needs to show both.

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Point, Size};

use super::Meta;
use crate::access;
use crate::col;
use crate::controls::choice::combo_box;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::layout::{Inset, Length, scroll};
use crate::render::Painter;
use crate::style::ControlSize;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The least width of the pane, of a tool's pane, and of a page beside it.
const PANE: f64 = 180.0;
const TOOL_PANE: f64 = 208.0;
const PAGE: f64 = 300.0;

/// The room round the list of pages above a page.
const ROUND_LIST: f64 = 11.0;

/// The window of `pane`, whose rows are `metas`, and the `page` it shows,
/// which fills its room itself or stands in a scroll.
pub(super) fn window<C>(
    pane: Element<C>,
    gate: Act,
    metas: &[Meta],
    page: Element<C>,
    fills: bool,
) -> Element<C> {
    let rows: Vec<&Meta> = metas.iter().filter(|meta| meta.act.is_some()).collect();
    let open = rows.iter().position(|meta| meta.selected);
    let key = open.map(|at| rows[at].key.clone());
    let picks = rows.iter().filter_map(|meta| Some((meta.label.clone(), meta.act.clone()?)));
    let list = combo_box(gate, picks, open);
    let (pane, page) = if fills {
        (pane, col![page.height(Length::Fill)].key(key))
    } else {
        (pane.control_size(ControlSize::Large), scroll(page).around(Inset::page()).key(key))
    };
    let kind = PagesKind { least: if fills { TOOL_PANE } else { PANE } };
    Element::new(Kind::Widget(Rc::new(kind)), vec![pane, list, page], false)
}

#[derive(Clone, Copy)]
struct PagesKind {
    /// The least width of the pane.
    least: f64,
}

impl ElementKind for PagesKind {
    fn name(&self) -> &'static str {
        "pages"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PagesWidget(*self))
    }
}

struct PagesWidget(PagesKind);

/// The places of the children.
const THE_PANE: usize = 0;
const THE_LIST: usize = 1;
const THE_PAGE: usize = 2;

impl AnyWidget for PagesWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PagesKind>() else { return };
        if kind.least != self.0.least {
            self.0 = *kind;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let own = cx.measure(THE_PANE, Constraints::loose(Size::new(f64::INFINITY, 0.0)));
        let pane = own.width.max(self.0.least);
        let least = pane + PAGE;
        // The page takes what the window has left, down to its end.
        let rest = |taken: Size| {
            let max = Size::new(
                (room.max.width - taken.width).max(0.0),
                (room.max.height - taken.height).max(0.0),
            );
            let fills = |length: f64| if length.is_finite() { length } else { 0.0 };
            Constraints { min: Size::new(fills(max.width), fills(max.height)), max }
        };
        if room.max.width < least {
            let inside = (room.max.width - 2.0 * ROUND_LIST).max(0.0);
            let list = Constraints::loose(Size::new(inside, room.max.height));
            let list = cx.measure(THE_LIST, list);
            cx.place(THE_LIST, Point::new(ROUND_LIST, ROUND_LIST), list);
            let above = list.height + 2.0 * ROUND_LIST;
            let page = cx.measure(THE_PAGE, rest(Size::new(0.0, above)));
            cx.place(THE_PAGE, Point::new(0.0, above), page);
            let width = page.width.max(list.width + 2.0 * ROUND_LIST);
            return room.fit(Size::new(width, above + page.height));
        }
        let page = cx.measure(THE_PAGE, rest(Size::new(pane, 0.0)));
        cx.place(THE_PAGE, Point::new(pane, 0.0), page);
        let high = if room.max.height.is_finite() { room.max.height } else { page.height };
        let pane = Constraints { min: Size::new(pane, high), max: Size::new(pane, high) };
        let pane = cx.measure(THE_PANE, pane);
        cx.place(THE_PANE, Point::new(0.0, 0.0), pane);
        room.fit(Size::new(pane.width + page.width, high))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
