// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's rows: each lays its cells in the widths of the table's
//! columns, and each cell tells the screen reader its column's title
//! (section 13.2 of the design).
//!
//! A row holds the widths the view's [`Shared`] gives at each layout, so a
//! column dragged wider changes every row the table shows without the
//! rows being described again.
//!
//! In a table whose rows scroll sideways the cell that names a row stays in
//! view: the row places it anew as the rows move, over the cells that pass
//! under it.

use std::any::Any;
use std::rc::Rc;

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, Kind};
use crate::layout::{Align, Point, Size, Space};
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::pass::lay_out_anew;

use super::shared::{Shared, Still};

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
        Box::new(RowWidget {
            shared: Rc::clone(&self.shared),
            columns: self.columns.clone(),
            still: Still::default(),
        })
    }
}

pub(super) struct RowWidget {
    shared: Rc<Shared>,
    columns: Vec<usize>,
    /// The cell that stays in view as the rows move sideways.
    still: Still,
}

/// Has the row of a table that `node` holds place its cells again, as the
/// one that stays in view does when the others move. Returns whether it
/// holds one.
pub(super) fn place_again(node: &mut Retained) -> bool {
    let widget: Option<&dyn Any> = node.state.as_ref().map(|state| state.as_ref() as &dyn Any);
    let holds =
        widget.is_some_and(<dyn Any>::is::<RowWidget>) || node.children.iter_mut().any(place_again);
    if holds {
        lay_out_anew(node);
    }
    holds
}

impl RowWidget {
    /// The columns the row has cells for, in the order of its children.
    pub(super) fn columns(&self) -> &[usize] {
        &self.columns
    }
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
        let widths = self.shared.widths_in(&self.columns, width);
        let mut cells = Vec::with_capacity(widths.len());
        let mut left = 0.0;
        let naming = Shared::naming(&self.columns);
        let row = widths.iter().flatten().sum();
        self.still = Still::default();
        for (cell, width) in widths.into_iter().enumerate().take(cx.len()) {
            // A column that left the table keeps its cell, which does not
            // show, so it is back as soon as there is room for it.
            let Some(width) = width else { continue };
            let mut at = left;
            if Some(cell) == naming {
                at = self.shared.stays_at(left, width);
                self.still = Still::new(cell, row, (left, at, width), cx.mirrors);
                // The cell's padding comes before what it holds.
                let in_view = at - self.shared.across().0.max(0.0);
                self.shared.names_from.set(in_view + cx.space(Space::Related));
            }
            cells.push((cell, at, cx.measure(cell, Constraints::width(width))));
            left += width;
        }
        let tallest = cells
            .iter()
            .map(|(_, _, size)| size.height)
            .fold(cx.token_size("control-size.row"), f64::max);
        for (cell, left, size) in cells {
            cx.place(cell, Point::new(left, ((tallest - size.height) / 2.0).round()), size);
        }
        room.fit(Size::new(width, tallest))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.still.paint_cells(cx, painter);
    }

    fn shows_at(&self, child: usize, at: Point) -> bool {
        self.still.shows_at(child, at)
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
    /// The cell holding `content`, in the column titled `title`, which is
    /// the header of its row in the column that names the rows.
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
            natural: 0.0,
        })
    }
}

pub(super) struct CellWidget {
    align: Align,
    row_header: bool,
    title: crate::Text,
    /// How wide the cell would have to be to show all of its content.
    natural: f64,
}

impl CellWidget {
    /// How wide the cell would have to be to show all of its content.
    pub(super) fn natural(&self) -> f64 {
        self.natural
    }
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
        let mut within = |most: f64| {
            cx.measure(
                0,
                Constraints { min: Size::new(0.0, 0.0), max: Size::new(most, f64::INFINITY) },
            )
        };
        let content = within(inner);
        // Content that fills the cell may be cut short, so its own width
        // is asked for apart.
        let own = if content.width < inner { content.width } else { within(f64::INFINITY).width };
        self.natural = own.ceil() + 2.0 * padding;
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
