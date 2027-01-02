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
//! Where the rows are wider than the view (`.wide()`) the list moves them
//! sideways, and the header's row is placed as far across as they are.
//!
//! After each layout it notes how wide the headers and the rows in view
//! would like each column to be (`Measured::natural`), which fitting a
//! column to what it holds reads.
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
use crate::window_tree::pass::lay_out_anew;

use super::columns::ColumnLayout;
use super::header::HeaderWidget;
use super::rows::{CellWidget, RowWidget};
use super::shared::{Measured, Shared};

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
            place: (0.0, false),
            inset: 0.0,
            wanted: None,
            measured: Measured::default(),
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
    /// How wide the table was, and whether it was mirrored.
    place: (f64, bool),
    /// The room beside the rows.
    inset: f64,
    /// Where a header is across, from the start of the rows' view, and how
    /// wide it is, which the next layout brings into view.
    wanted: Option<(f64, f64)>,
    /// What the last layout measured.
    measured: Measured,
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

    /// Measures the header's row for columns with `room`. The row reads
    /// its cells' widths from the table's shared state, so a change of them
    /// has it laid out again.
    fn measure_head(&mut self, cx: &mut LayoutCx<'_>, room: f64) -> Size {
        let widths = self.shared.widths_in(&self.shared.arrange(), room);
        if widths != self.measured.widths {
            cx.children[0].dirty.layout = true;
        }
        let natural = std::mem::take(&mut self.measured.natural);
        self.measured = Measured { room, widths, natural };
        self.shared.set_measured(self.measured.clone());
        cx.measure(0, Constraints::width(self.measured.widths.iter().flatten().sum()))
    }

    /// Notes how wide each column would have to be for the headers and the
    /// rows in view to show all they hold.
    fn note_natural(&mut self, head: &Retained, list: &Retained) {
        self.measured.natural = vec![0.0; self.shared.columns.len()];
        self.shared.set_measured(self.measured.clone());
        for_each_widget(head, &mut |header: &HeaderWidget, _| {
            self.shared.note_natural(header.column(), header.natural());
        });
        for_each_widget(list, &mut |row: &RowWidget, node| {
            for (column, cell) in row.columns().iter().zip(&node.children) {
                for_each_widget(cell, &mut |cell: &CellWidget, _| {
                    self.shared.note_natural(*column, cell.natural());
                });
            }
        });
        self.measured = self.shared.measured();
    }
}

/// Calls `f` with each widget of the type `W` that is `node`'s or below
/// it, and its node, without looking below one that is.
fn for_each_widget<W: AnyWidget>(node: &Retained, f: &mut impl FnMut(&W, &Retained)) {
    let widget: Option<&dyn Any> = node.state.as_ref().map(|state| state.as_ref() as &dyn Any);
    match widget.and_then(|widget| widget.downcast_ref::<W>()) {
        Some(widget) => f(widget, node),
        None => node.children.iter().for_each(|child| for_each_widget(child, f)),
    }
}

/// Marks `node` and what is under it to be laid out and drawn again.
fn lay_out_again(node: &mut Retained) {
    node.dirty.layout = true;
    node.dirty.paint = true;
    node.children.iter_mut().for_each(lay_out_again);
}

/// The widget of the list whose node is `list`.
fn widget_of(list: &Retained) -> Option<&ListWidget> {
    let widget: &dyn Any = list.state.as_ref()?.as_ref();
    widget.downcast_ref::<ListWidget>()
}

fn widget_mut(list: &mut Retained) -> Option<&mut ListWidget> {
    let widget: &mut dyn Any = list.state.as_mut()?.as_mut();
    widget.downcast_mut::<ListWidget>()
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
        let (across, room) = self.shared.across();
        self.shared = Rc::clone(&kind.shared);
        self.shared.move_across(across, room);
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

    /// The rows, whose child comes after the header's.
    fn entry(&self) -> Option<usize> {
        Some(1)
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let Some(list) = cx.len().checked_sub(1) else { return room.fit(Size::new(width, 0.0)) };
        self.follow_layout(&mut cx.children[list]);
        let inset = self.shared.inset().map_or(0.0, |inset| inset.px(cx.inherited.tokens));
        // The rows' check boxes stand before their first column.
        let checks = widget_of(&cx.children[list]).map_or(0.0, ListWidget::check_room);
        let columns = |track: f64| (width - track - 2.0 * inset - checks).max(0.0);
        self.place = (width, cx.mirrors);
        self.inset = inset;
        if let Some((start, wide)) = self.wanted.take()
            && let Some(rows) = widget_mut(&mut cx.children[list])
            && rows.bring_across(start, wide)
        {
            cx.children[list].dirty.layout = true;
        }
        let mut head = self.measure_head(cx, columns(self.track));
        self.header = head.height;
        let height = (room.max.height - self.header).max(0.0);
        let rows = Constraints { min: Size::new(width, 0.0), max: Size::new(width, height) };
        let across = self.shared.across();
        let rows_size = cx.measure(list, rows);
        // The header that stays in view is placed by how far the rows moved.
        let moved = self.shared.across() != across;
        // The room the list's scroll bar takes beside its rows.
        let track = widget_of(&cx.children[list]).map_or(0.0, |list| list.track);
        if track != self.track || moved {
            self.track = track;
            if moved {
                lay_out_anew(&mut cx.children[0]);
            }
            head = self.measure_head(cx, columns(track));
        }
        let across = if self.shared.is_wide() { self.shared.across().0 } else { -checks };
        cx.place(0, Point::new(inset - across, 0.0), head);
        cx.place(list, Point::new(0.0, self.header), rows_size);
        self.note_natural(&cx.children[0], &cx.children[list]);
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

    /// Has the rows move sideways to where the header in `area` shows; the
    /// list brings what is in a row into view itself.
    fn reveal(&mut self, area: Rect) -> bool {
        if !self.shared.is_wide() || area.top() >= self.header {
            return false;
        }
        let (width, mirrored) = self.place;
        let from_start = if mirrored { width - area.right() } else { area.left() };
        let start = from_start - self.inset;
        let shows = start >= 0.0 && start + area.width() <= self.shared.across().1;
        self.wanted = (!shows).then_some((start, area.width()));
        !shows
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Table);
    }
}
