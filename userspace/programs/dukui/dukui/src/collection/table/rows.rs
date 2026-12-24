// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's rows: each lays its cells in the widths of the table's
//! columns, and each cell tells the screen reader its column's title
//! (section 13.2 of the design).
//!
//! A row holds the widths the view's [`Shared`] gives at each layout, so a
//! column dragged wider changes every row the table shows without the
//! rows being described again.

use std::any::Any;
use std::rc::Rc;

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, Kind};
use crate::layout::{Align, Point, Size, Space};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

use super::columns::pixel_widths;
use super::shared::Shared;

/// A row of a table, whose children are its cells.
pub(super) struct RowKind {
    shared: Rc<Shared>,
    /// The columns the row has cells for, in the order of its children.
    columns: Vec<usize>,
}

impl RowKind {
    /// A row of `cells`, one for each of `columns`.
    pub(super) fn element<C>(
        shared: &Rc<Shared>,
        columns: Vec<usize>,
        cells: Vec<Element<C>>,
    ) -> Element<C> {
        let kind = RowKind { shared: Rc::clone(shared), columns };
        Element::new(Kind::Widget(Rc::new(kind)), cells, false)
    }
}

impl ElementKind for RowKind {
    fn name(&self) -> &'static str {
        "table_row"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowWidget { shared: Rc::clone(&self.shared), columns: self.columns.clone() })
    }
}

struct RowWidget {
    shared: Rc<Shared>,
    columns: Vec<usize>,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RowKind>() else { return };
        if !Rc::ptr_eq(&self.shared, &kind.shared) || self.columns != kind.columns {
            self.shared = Rc::clone(&kind.shared);
            self.columns.clone_from(&kind.columns);
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let lengths: Vec<_> = self.columns.iter().map(|at| self.shared.length_of(*at)).collect();
        let widths = pixel_widths(&lengths, width);
        let cells = cx.len().min(widths.len());
        let sizes: Vec<Size> =
            (0..cells).map(|cell| cx.measure(cell, Constraints::width(widths[cell]))).collect();
        let tallest =
            sizes.iter().map(|size| size.height).fold(cx.token_size("control-size.row"), f64::max);
        let mut left = 0.0;
        for (cell, size) in sizes.iter().enumerate() {
            cx.place(cell, Point::new(left, 0.0), Size::new(size.width, tallest));
            left += widths[cell];
        }
        room.fit(Size::new(width, tallest))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// One cell of a row: the app's element for it, set in the column's
/// alignment.
pub(super) struct CellKind {
    align: Align,
    row_header: bool,
    title: crate::Text,
}

impl CellKind {
    /// The cell holding `content`, in the column titled `title`. The
    /// cells of the first column are the rows' headers.
    pub(super) fn element<C>(
        content: Element<C>,
        title: crate::Text,
        align: Align,
        row_header: bool,
    ) -> Element<C> {
        let kind = CellKind { align, row_header, title };
        // The reader names a cell by what it holds, however many parts.
        Element::new(Kind::Widget(Rc::new(kind)), vec![content], false)
            .modified(|modifiers| modifiers.read_as_one = true)
    }
}

impl ElementKind for CellKind {
    fn name(&self) -> &'static str {
        "table_cell"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CellWidget {
            align: self.align,
            row_header: self.row_header,
            title: self.title.clone(),
        })
    }
}

struct CellWidget {
    align: Align,
    row_header: bool,
    title: crate::Text,
}

impl AnyWidget for CellWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<CellKind>() else { return };
        if kind.align != self.align {
            self.align = kind.align;
            cx.relayout();
        }
        if kind.row_header != self.row_header || kind.title != self.title {
            self.row_header = kind.row_header;
            self.title.clone_from(&kind.title);
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        if cx.len() == 0 {
            return room.fit(Size::new(width, 0.0));
        }
        let padding = cx.space(Space::Related);
        let inner = (width - 2.0 * padding).max(0.0);
        let content = cx.measure(
            0,
            Constraints { min: Size::new(0.0, 0.0), max: Size::new(inner, f64::INFINITY) },
        );
        let left = match self.align {
            Align::Center => (width - content.width) / 2.0,
            Align::End => width - padding - content.width,
            Align::Start | Align::Stretch | Align::Baseline => padding,
        };
        cx.place(0, Point::new(left.max(0.0), 0.0), content);
        room.fit(Size::new(width, content.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(if self.row_header { Role::RowHeader } else { Role::Cell });
        node.set_description(self.title.clone());
    }
}
