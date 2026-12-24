// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid list's rows and cells as the window tree holds them: a row lays
//! its cells in equal columns, and a cell shows whether it is selected and
//! tells the screen reader its place among the items (section 13.1 of the
//! design).

use std::any::Any;
use std::rc::Rc;

use crate::access::{self, Role, State};
use crate::element::{ElementKind, Kind, MadeAt, Node};
use crate::layout::{Point, Size};
use crate::modifiers::Modifiers;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// A row of a grid list, whose children are its cells.
#[derive(Clone, Copy)]
pub(super) struct RowKind {
    /// How many cells a full row holds.
    pub(super) columns: usize,
}

impl RowKind {
    /// The node of a row of `cells`.
    pub(super) fn node(self, cells: Vec<Rc<Node>>) -> Rc<Node> {
        Rc::new(Node {
            kind: Kind::Widget(Rc::new(self)),
            key: None,
            name: None,
            offers: Vec::new(),
            models: Vec::new(),
            modifiers: Rc::default(),
            made: cells.first().map_or_else(MadeAt::here, |cell| cell.made),
            children: cells,
            from_iterator: false,
        })
    }
}

impl ElementKind for RowKind {
    fn name(&self) -> &'static str {
        "grid_row"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowWidget { columns: self.columns })
    }
}

struct RowWidget {
    columns: usize,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RowKind>()
            && kind.columns != self.columns
        {
            self.columns = kind.columns;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let each = width / self.columns as f64;
        let sizes: Vec<Size> =
            (0..cx.len()).map(|cell| cx.measure(cell, Constraints::width(each))).collect();
        for (cell, size) in sizes.iter().enumerate() {
            cx.place(cell, Point::new(each * cell as f64, 0.0), *size);
        }
        room.fit(Size::new(width, sizes.iter().map(|size| size.height).fold(0.0, f64::max)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// One cell of a grid list's row: what the app described for the item, set
/// in the middle of its column.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CellKind {
    /// The item's place among the items, from 1, of `count`.
    pub(super) position: usize,
    pub(super) count: usize,
    pub(super) selected: bool,
}

impl CellKind {
    /// The node of the cell that holds `content`, which the reader reads
    /// as one thing.
    pub(super) fn node(self, content: Rc<Node>) -> Rc<Node> {
        let modifiers = Modifiers { read_as_one: true, ..Modifiers::default() };
        Rc::new(Node {
            kind: Kind::Widget(Rc::new(self)),
            key: None,
            name: None,
            offers: Vec::new(),
            models: Vec::new(),
            modifiers: Rc::new(modifiers),
            made: content.made,
            children: vec![content],
            from_iterator: false,
        })
    }
}

impl ElementKind for CellKind {
    fn name(&self) -> &'static str {
        "grid_cell"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CellWidget { kind: *self })
    }
}

struct CellWidget {
    kind: CellKind,
}

impl AnyWidget for CellWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<CellKind>()
            && *kind != self.kind
        {
            self.kind = *kind;
            cx.accessibility_changed();
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        if cx.len() == 0 {
            return room.fit(Size::new(width, 0.0));
        }
        let content = cx.measure(
            0,
            Constraints { min: Size::new(0.0, 0.0), max: Size::new(width, f64::INFINITY) },
        );
        cx.place(0, Point::new(((width - content.width) / 2.0).max(0.0), 0.0), content);
        room.fit(Size::new(width, content.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.kind.selected {
            painter.fill(&cx.bounds(), cx.color_named("selection"));
        }
        cx.paint_children_of_item(self.kind.selected, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::GridCell);
        node.set_position(self.kind.position, self.kind.count);
        node.add_action(access::Action::ScrollIntoView);
        if self.kind.selected {
            node.set_state(State::Selected);
        }
    }
}
