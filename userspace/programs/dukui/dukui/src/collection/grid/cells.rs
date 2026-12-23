// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid list's rows and cells as the window tree holds them: a row lays
//! its cells side by side as `columns.rs` says, and a cell shows whether it
//! is selected and tells the screen reader its place among the items
//! (section 13.1 of the design).

use std::any::Any;
use std::rc::Rc;

use crate::access::{self, Role, State};
use crate::controls::look::LookState;
use crate::element::{ElementKind, Kind, MadeAt, Node};
use crate::layout::{Point, Size};
use crate::modifiers::Modifiers;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

use super::Shape;

/// A row of a grid list, whose children are its cells.
#[derive(Clone, Copy)]
pub(super) struct RowKind {
    pub(super) shape: Shape,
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
        Box::new(RowWidget { shape: self.shape })
    }
}

struct RowWidget {
    shape: Shape,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RowKind>()
            && kind.shape != self.shape
        {
            self.shape = kind.shape;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let tokens = cx.inherited.tokens;
        let across = self.shape.across(width, tokens);
        let sizes: Vec<Size> =
            (0..cx.len()).map(|cell| cx.measure(cell, Constraints::width(across.width))).collect();
        let tallest = sizes.iter().map(|size| size.height).fold(0.0, f64::max);
        for cell in 0..sizes.len() {
            // As tall as the tallest, so the looks of the cells line up.
            let size = Size::new(across.width, tallest);
            cx.place(cell, Point::new(across.start(cell), 0.0), size);
        }
        // The room between two rows is the upper one's, so a row's height
        // says where the next starts.
        room.fit(Size::new(width, tallest + self.shape.gap.px(tokens)))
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
        let state = LookState { selected: self.kind.selected, ..LookState::default() };
        cx.item(painter, state, cx.bounds());
        for child in 0..cx.len() {
            cx.paint_child_of_item(child, self.kind.selected, painter);
        }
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
