// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's widget: the header's cells above the list of rows, which it
//! keeps in the same widths (section 13.2 of the design).
//!
//! Its children are the header's row, which holds a cell for each column
//! that shows (`head.rs`), and then the list. It lays the header out at
//! the width the rows have
//! once the list's scroll bar takes its room, so the columns of the header
//! and of every row end at the same place. When the layout of the columns
//! changes under it, as a dragged header edge changes a width, it has the
//! rows laid out again: they read the widths when they lay out, and are
//! not described again.
//!
//! When the app does not keep the layout (`.columns(value, make)`), the
//! widget does, from one view of the table to the next.

use std::any::Any;
use std::rc::Rc;

use dukui_tokens::Token;

use crate::access::{self, Role};
use crate::collection::ListWidget;
use crate::element::ElementKind;
use crate::keep::Kept;
use crate::layout::{Point, Rect, Size};
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

use super::columns::{ColumnLayout, pixel_widths};
use super::shared::Shared;

/// A table's element.
pub(super) struct TableKind {
    pub(super) shared: Rc<Shared>,
}

impl ElementKind for TableKind {
    fn name(&self) -> &'static str {
        "table"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TableWidget {
            shared: Rc::clone(&self.shared),
            layout: ColumnLayout::new(),
            arranged: ColumnLayout::new(),
            track: 0.0,
            header: 0.0,
            widths: Vec::new(),
        })
    }
}

struct TableWidget {
    shared: Rc<Shared>,
    /// The layout the widget keeps for a table whose app does not.
    layout: ColumnLayout,
    /// The layout the rows were last laid out for.
    arranged: ColumnLayout,
    /// The room the list's scroll bar took at the last layout.
    track: f64,
    /// How tall the header was at the last layout.
    header: f64,
    /// The widths of the header's cells at the last layout.
    widths: Vec<f64>,
}

impl TableWidget {
    /// Has every row laid out again if the layout of the columns changed
    /// since they were.
    fn follow_layout(&mut self, list: &mut Retained) {
        if self.shared.widget_keeps_layout() {
            self.layout = self.shared.layout();
        }
        let current = self.shared.layout();
        if current != self.arranged {
            self.arranged = current;
            lay_out_again(list);
        }
    }

    /// The widths of the header's cells and of the columns of each row,
    /// with the list's scroll bar taking `track` of `width`.
    fn widths_for(&self, width: f64, track: f64) -> Vec<f64> {
        let lengths: Vec<_> =
            self.shared.arrange().iter().map(|shown| self.shared.length_of(shown.column)).collect();
        pixel_widths(&lengths, (width - track).max(0.0))
    }
}

impl TableWidget {
    /// Measures the header's row with cells `widths` wide. The row reads
    /// the widths from the table's shared state, so a change of them has
    /// it laid out again.
    fn measure_head(&mut self, cx: &mut LayoutCx<'_>, widths: Vec<f64>) -> Size {
        self.shared.set_widths(&widths);
        if widths != self.widths {
            cx.children[0].dirty.layout = true;
            self.widths = widths;
        }
        cx.measure(0, Constraints::width(self.widths.iter().sum()))
    }
}

/// Marks `node` and what is under it to be laid out and drawn again.
fn lay_out_again(node: &mut Retained) {
    node.dirty.layout = true;
    node.dirty.paint = true;
    node.children.iter_mut().for_each(lay_out_again);
}

/// The room a list's scroll bar takes beside its rows.
fn track_of(list: &Retained) -> f64 {
    let Some(widget) = list.state.as_ref() else { return 0.0 };
    let widget: &dyn Any = widget.as_ref();
    widget.downcast_ref::<ListWidget>().map_or(0.0, |list| list.track)
}

/// The node of the list a table holds, when `node` is a table's.
pub(crate) fn list_of(node: &mut Retained) -> Option<&mut Retained> {
    let widget: &dyn Any = node.state.as_ref()?.as_ref();
    widget.is::<TableWidget>().then_some(())?;
    node.children.last_mut()
}

impl AnyWidget for TableWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<TableKind>() else { return };
        self.shared = Rc::clone(&kind.shared);
        if self.shared.widget_keeps_layout() {
            self.shared.set_layout(self.layout.clone());
        }
        cx.relayout();
    }

    fn kept(&self) -> Option<Kept> {
        // A layout the app keeps is its own to store.
        if !self.shared.widget_keeps_layout() {
            return None;
        }
        let columns = self.shared.layout().kept()?;
        Some(Kept { columns: Some(columns), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        if let Some(columns) = &kept.columns
            && self.shared.widget_keeps_layout()
        {
            self.layout = ColumnLayout::of_kept(columns, &self.shared.columns);
            self.shared.set_layout(self.layout.clone());
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let Some(list) = cx.len().checked_sub(1) else { return room.fit(Size::new(width, 0.0)) };
        self.follow_layout(&mut cx.children[list]);
        let mut head = self.measure_head(cx, self.widths_for(width, self.track));
        self.header = head.height;
        let height = (room.max.height - self.header).max(0.0);
        let rows = Constraints { min: Size::new(width, 0.0), max: Size::new(width, height) };
        let rows_size = cx.measure(list, rows);
        let track = track_of(&cx.children[list]);
        if track != self.track {
            self.track = track;
            head = self.measure_head(cx, self.widths_for(width, track));
        }
        cx.place(0, Point::new(0.0, 0.0), head);
        cx.place(list, Point::new(0.0, self.header), rows_size);
        room.fit(Size::new(width, self.header + rows_size.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let bounds = cx.bounds();
        let rule = Rect::new(
            Point::new(bounds.left(), bounds.top() + self.header - 1.0),
            Size::new(bounds.width(), 1.0),
        );
        painter.fill(&rule, cx.color(Token::Border));
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Table);
    }
}
