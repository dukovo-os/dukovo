// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's header row: the header's cells in one node, which the reader
//! hears as the row of column headers above the table's rows (section
//! 13.2 of the design).
//!
//! The table's widget decides the cells' widths, since the list's scroll
//! bar takes room from them, and hands them over in [`Shared`] before it
//! measures the row; the row lays its cells out side by side by them.

use std::any::Any;
use std::rc::Rc;

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, Kind};
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

use super::shared::Shared;

/// The header row, which holds the header's cells.
pub(super) struct HeadKind {
    shared: Rc<Shared>,
}

impl HeadKind {
    /// The row of `cells`, the header's cells in the order of the columns.
    pub(super) fn element<C>(shared: &Rc<Shared>, cells: Vec<Element<C>>) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(HeadKind { shared: Rc::clone(shared) })), cells, false)
    }
}

impl ElementKind for HeadKind {
    fn name(&self) -> &'static str {
        "table_head"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(HeadWidget { shared: Rc::clone(&self.shared) })
    }
}

struct HeadWidget {
    shared: Rc<Shared>,
}

impl AnyWidget for HeadWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<HeadKind>() else { return };
        self.shared = Rc::clone(&kind.shared);
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let widths = self.shared.widths();
        let cells: Vec<Size> =
            (0..cx.len()).map(|cell| cx.measure(cell, Constraints::width(widths[cell]))).collect();
        let mut left = 0.0;
        for (cell, size) in cells.iter().enumerate() {
            cx.place(cell, Point::new(left, 0.0), *size);
            left += widths[cell];
        }
        let height = cells.iter().map(|size| size.height).fold(0.0, f64::max);
        room.fit(Size::new(left, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Row);
    }
}
