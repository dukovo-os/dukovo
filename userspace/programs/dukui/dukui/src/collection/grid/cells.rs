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
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

use super::super::busy::{over_cell, room_in_cell};
use super::super::checks::CHECK_ROOM;
use super::super::rename::first_text;
use super::super::state::Apart;
use super::Shape;

/// A row of a grid list, whose children are its cells.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct RowKind {
    pub(super) shape: Shape,
    /// Whether the row is a column of a grid that scrolls sideways, with
    /// its cells one under the other.
    pub(super) down: bool,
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
            modifiers: Modifiers::none(),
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
        Box::new(RowWidget { kind: *self })
    }
}

struct RowWidget {
    kind: RowKind,
}

impl RowWidget {
    /// Lays the cells one under the other, each as tall as the tallest, or
    /// taller where `room` says how tall they are at the least together, as
    /// the grid does to have the cells of every column line up.
    fn lay_down(&self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = room.max.width;
        let gap = self.kind.shape.gap.px(cx.inherited.tokens);
        let tallest = (0..cx.len())
            .map(|cell| cx.measure(cell, Constraints::width(width)).height)
            .fold(0.0, f64::max);
        let cells = cx.len().max(1) as f64;
        let step = (tallest + gap).max(room.min.height / cells);
        for cell in 0..cx.len() {
            let size = Size::new(width, step - gap);
            cx.place(cell, Point::new(0.0, step * cell as f64), size);
        }
        Size::new(width, step * cells)
    }
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RowKind>()
            && *kind != self.kind
        {
            self.kind = *kind;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if self.kind.down {
            return self.lay_down(cx, room);
        }
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let tokens = cx.inherited.tokens;
        let across = self.kind.shape.across(width, tokens);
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
        room.fit(Size::new(width, tallest + self.kind.shape.gap.px(tokens)))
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
/// in the middle of its column or over all of it, with the chip of an item
/// that is busy over it.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct CellKind {
    /// The item's place among the items, from 1, of `count`.
    pub(super) position: usize,
    pub(super) count: usize,
    pub(super) selected: bool,
    /// Whether its ground shows that it is selected.
    pub(super) grounds: bool,
    pub(super) apart: Apart,
    /// Where the first words of what it holds are, from the cell down,
    /// which a chip leaves clear.
    pub(super) name: Option<Vec<usize>>,
    /// Whether what it holds is as wide as the cell.
    pub(super) fills: bool,
    /// Whether it leaves room at its start for a check box.
    pub(super) checks: bool,
}

impl CellKind {
    /// The node of the cell that holds `content`, which the reader reads
    /// as one thing, as a list's row is: by `named`, the item's
    /// `.row_name`, or its first text, and described by the rest; and `chip`
    /// where the item is busy.
    pub(super) fn node(
        mut self,
        content: Rc<Node>,
        named: Option<Text>,
        chip: Option<Rc<Node>>,
    ) -> Rc<Node> {
        if chip.is_some() {
            let below = |path: Vec<usize>| std::iter::once(0).chain(path).collect();
            self.name = first_text(&content).map(below);
        }
        let modifiers = Modifiers {
            read_as_one: true,
            accessible_name: named,
            description: content.wrapped().modifiers.description.clone(),
            ..Modifiers::default()
        };
        Rc::new(Node {
            kind: Kind::Widget(Rc::new(self)),
            key: None,
            name: None,
            offers: Vec::new(),
            models: Vec::new(),
            modifiers: Rc::new(modifiers),
            made: content.made,
            children: std::iter::once(content).chain(chip).collect(),
            from_iterator: false,
        })
    }
}

impl ElementKind for CellKind {
    fn name(&self) -> &'static str {
        "grid_cell"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CellWidget { kind: self.clone() })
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
            let own = &self.kind;
            if (&kind.name, kind.fills, kind.checks) != (&own.name, own.fills, own.checks) {
                cx.relayout();
            }
            self.kind = kind.clone();
            cx.accessibility_changed();
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        if cx.len() == 0 {
            return room.fit(Size::new(width, 0.0));
        }
        let lead = if self.kind.checks { CHECK_ROOM } else { 0.0 };
        let rest = (width - lead).max(0.0);
        // What fills its column is as tall as the row too, as cards beside
        // each other are.
        let least =
            if self.kind.fills { Size::new(rest, room.min.height) } else { Size::default() };
        let content =
            cx.measure(0, Constraints { min: least, max: Size::new(rest, f64::INFINITY) });
        let start = lead + ((rest - content.width) / 2.0).max(0.0);
        cx.place(0, Point::new(start, 0.0), content);
        let size = room.fit(Size::new(width, content.height));
        if cx.len() > 1 {
            let name = self.kind.name.as_ref().and_then(|path| cx.place_below(path));
            let most = room_in_cell(size, name, cx.token_size("control-size.row"));
            let chip = cx.measure(1, Constraints::loose(most));
            cx.place(1, over_cell(size, chip, name), chip);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let selected = self.kind.selected && self.kind.grounds;
        let state = LookState { selected, ..LookState::default() };
        cx.item(painter, state, cx.bounds());
        if cx.len() > 0 {
            painter.opacity(self.kind.apart.opacity(), |painter| {
                // What is drawn again holds no shadow, which the grid may
                // have drawn before its items.
                cx.cast_shadow(0, painter);
                cx.repeat_child_of_item(0, selected, painter);
            });
        }
        if cx.len() > 1 {
            cx.paint_child(1, painter);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::GridCell);
        node.set_row();
        node.set_position(self.kind.position, self.kind.count);
        node.add_action(access::Action::ScrollIntoView);
        if self.kind.selected {
            node.set_state(State::Selected);
        }
        if self.kind.apart == Apart::Busy {
            node.set_state(State::Busy);
        }
    }
}
