// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wrapper the window host puts around each row and header it
//! describes for a list: what the screen reader hears of the row's place
//! (section 17), "3 of 41" and selected, or a section's header as a
//! heading with its count and whether it is folded. A tree's item is read
//! as a tree item, with its level and whether it is expanded.

use std::any::Any;

use crate::access::{self, Role, State};
use crate::element::ElementKind;
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The level of a section's header among the window's headings.
const HEADER_LEVEL: u8 = 3;

/// What a list's child is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// An item's row, which the reader hears as `role`: its place among
    /// the items, from 1, of `count`. In a tree the place is among the
    /// item's siblings, `level` is the item's depth from 1 for the roots,
    /// and `expanded` says whether an item that is not a leaf shows its
    /// children. `activates` says whether the list activates the item,
    /// as Enter does, which the reader may then do.
    Item {
        role: Role,
        position: usize,
        count: usize,
        selected: bool,
        level: Option<usize>,
        expanded: Option<bool>,
        activates: bool,
    },
    /// A section's header: how many items the section holds, and whether
    /// it is folded where it folds.
    Header { items: usize, folded: Option<bool> },
}

impl RowKind {
    /// Whether the reader hears the row as one thing, as the row of a list
    /// is, and not cell by cell, as a table's row is.
    pub(crate) fn reads_as_one(self) -> bool {
        !matches!(self, RowKind::Item { role: Role::Row, .. })
    }
}

impl ElementKind for RowKind {
    fn name(&self) -> &'static str {
        "list_row"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowWidget { kind: *self })
    }
}

/// A list's child: its one child is the row the app described.
struct RowWidget {
    kind: RowKind,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RowKind>()
            && *kind != self.kind
        {
            self.kind = *kind;
            cx.accessibility_changed();
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.min;
        }
        let size = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), size);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match self.kind {
            RowKind::Item { role, position, count, selected, level, expanded, activates } => {
                node.set_role(role);
                node.set_row();
                node.set_position(position, count);
                // The reader may scroll a row it reads into sight. What it
                // does to a row reaches the list, which acts on that row.
                node.add_action(access::Action::ScrollIntoView);
                if activates {
                    node.add_action(access::Action::Default);
                }
                if selected {
                    node.set_state(State::Selected);
                }
                if let Some(level) = level {
                    node.set_level(level);
                }
                match expanded {
                    Some(true) => {
                        node.set_state(State::Expanded);
                        node.add_action(access::Action::Collapse);
                    }
                    Some(false) => {
                        node.set_state(State::Collapsed);
                        node.add_action(access::Action::Expand);
                    }
                    None => {}
                }
            }
            RowKind::Header { items, folded } => {
                node.set_heading_level(HEADER_LEVEL);
                node.set_description(Text::message("dukui-list-section-items").arg("count", items));
                match folded {
                    Some(true) => {
                        node.set_state(State::Collapsed);
                        node.add_action(access::Action::Expand);
                    }
                    Some(false) => {
                        node.set_state(State::Expanded);
                        node.add_action(access::Action::Collapse);
                    }
                    None => {}
                }
            }
        }
    }
}
