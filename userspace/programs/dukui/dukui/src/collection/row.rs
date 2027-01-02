// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wrapper the window host puts around each row and header it
//! describes for a list: what the screen reader hears of the row's place
//! (section 17), "3 of 41" and selected, or a section's header as a
//! heading with its count and whether it is folded. A tree's item is read
//! as a tree item, with its level and whether it is expanded.
//!
//! It draws the row of an item that stands apart fainter, with a chip over
//! its end that says what is being done to one that is busy (`busy.rs`).
//!
//! It leaves room at the start of a row for its check box, which the list
//! draws (`checks.rs`), and draws the arrow of a header whose section
//! folds, with a line to the end of the row.

use std::any::Any;

use dukui_tokens::Token;

use crate::access::{self, Role, State};
use crate::element::ElementKind;
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;

use super::busy::EDGE;
use super::checks::CHECK_ROOM;
use super::state::Apart;
use super::ticks::TickState;
use super::tree::{narrowed, paint_arrow};

/// How wide the place of a header's arrow is, at the header's start.
pub(super) const HEADER_ARROW: f64 = 20.0;

/// How far the line after a header's words is from them.
const RULE_GAP: f64 = 8.0;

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
    /// as Enter does, which the reader may then do, and `checks` whether
    /// the row has a check box. `apart` says how the row stands apart from
    /// the rest: the chip of a busy one is its second child.
    Item {
        role: Role,
        position: usize,
        count: usize,
        selected: bool,
        level: Option<usize>,
        expanded: Option<bool>,
        activates: bool,
        checks: bool,
        apart: Apart,
        tick: Option<TickState>,
    },
    /// A section's header: how many items the section holds, and whether it
    /// is folded where it folds.
    Header { items: usize, folded: Option<bool>, tick: Option<TickState> },
}

impl RowKind {
    /// Whether the reader hears the row as one thing, as the row of a list
    /// is, and not cell by cell, as a table's row is.
    pub(crate) fn reads_as_one(self) -> bool {
        !matches!(self, RowKind::Item { role: Role::Row, .. })
    }

    /// How the row stands apart from the rest.
    pub(crate) fn apart(self) -> Apart {
        match self {
            RowKind::Item { apart, .. } => apart,
            RowKind::Header { .. } => Apart::No,
        }
    }

    /// The row of an item, which stands apart as `apart` says.
    pub(crate) fn standing(mut self, stands: Apart) -> RowKind {
        if let RowKind::Item { apart, .. } = &mut self {
            *apart = stands;
        }
        self
    }

    /// The room left at the start of the row: for a check box, or the arrow
    /// of a header.
    fn lead(self) -> f64 {
        match self {
            RowKind::Item { checks: true, .. } => CHECK_ROOM,
            RowKind::Header { folded, tick, .. } => {
                folded.map_or(0.0, |_| HEADER_ARROW) + tick.map_or(0.0, |_| CHECK_ROOM)
            }
            RowKind::Item { .. } => 0.0,
        }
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

/// Draws the arrow before a header's words, and the line after them.
fn paint_heading(cx: &PaintCx<'_>, painter: &mut Painter<'_>, folded: bool) {
    let bounds = cx.bounds();
    let Some(words) = cx.child_place(0) else { return };
    let middle = words.top() + words.height() / 2.0;
    let (arrow, line) = match cx.direction() {
        Direction::LeftToRight => {
            (bounds.left() + HEADER_ARROW / 2.0, words.right() + RULE_GAP..bounds.right())
        }
        Direction::RightToLeft => {
            (bounds.right() - HEADER_ARROW / 2.0, bounds.left()..words.left() - RULE_GAP)
        }
    };
    paint_arrow(cx, painter, Point::new(arrow, middle), !folded);
    if line.start < line.end {
        let size = Size::new(line.end - line.start, 1.0);
        let line = Rect::new(Point::new(line.start, middle.round()), size);
        painter.fill(&line, cx.color(Token::Border));
    }
}

/// Tells the reader whether a row with a tick box is checked, ahead of what
/// else describes the row, and lets it tick: by a press, or by a name of its
/// own where a press `opens` the row.
fn say_tick(node: &mut access::Node, tick: TickState, opens: bool) {
    match tick {
        TickState::On => node.set_state(State::Checked),
        TickState::Partly => node.set_state(State::Mixed),
        TickState::Off => node.add_to_description([Text::message("dukui-tick-off")]),
    }
    if opens {
        let does = if tick == TickState::On { "dukui-untick-row" } else { "dukui-tick-row" };
        node.add_command(access::TICK_ID, Text::message(does));
    } else {
        node.add_action(access::Action::Default);
    }
}

/// A list's child: its first child is the row the app described, and the
/// chip of a busy one its second.
struct RowWidget {
    kind: RowKind,
}

impl RowWidget {
    /// Lays out the row in `room` with a chip over its end. The cells of a
    /// table keep their places under it, and what else a row shows ends
    /// before it.
    fn with_chip(&self, cx: &mut LayoutCx<'_>, room: Constraints, lead: f64) -> Size {
        let whole = cx.measure(0, narrowed(room, lead));
        let size = room.fit(Size::new(lead + whole.width, whole.height));
        let most = Size::new((size.width - lead - 2.0 * EDGE).max(0.0), size.height);
        let chip = cx.measure(1, Constraints::loose(most));
        let start = size.width - chip.width - EDGE;
        let row = if self.kind.reads_as_one() {
            let left = start - EDGE - lead;
            cx.measure(
                0,
                Constraints {
                    min: Size::new(0.0, whole.height),
                    max: Size::new(left.max(0.0), whole.height),
                },
            )
        } else {
            whole
        };
        cx.place(0, Point::new(lead, 0.0), row);
        cx.place(1, Point::new(start, ((size.height - chip.height) / 2.0).round()), chip);
        size
    }
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RowKind>()
            && *kind != self.kind
        {
            if kind.lead() != self.kind.lead() {
                cx.relayout();
            }
            self.kind = *kind;
            cx.accessibility_changed();
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.min;
        }
        let lead = self.kind.lead();
        if cx.len() > 1 {
            return self.with_chip(cx, room, lead);
        }
        if lead == 0.0 {
            let size = cx.measure(0, room);
            cx.place(0, Point::new(0.0, 0.0), size);
            return room.fit(size);
        }
        let mut inner = narrowed(room, lead);
        if matches!(self.kind, RowKind::Header { .. }) {
            // As wide as its words, so the line starts after them.
            inner.min.width = 0.0;
        }
        let size = cx.measure(0, inner);
        cx.place(0, Point::new(lead, 0.0), size);
        room.fit(Size::new(lead + size.width, size.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.inherited.row_extent = Some((cx.bounds().top(), cx.bounds().bottom()));
        if let RowKind::Header { folded: Some(folded), .. } = self.kind {
            paint_heading(cx, painter, folded);
        }
        let apart = self.kind.apart();
        if apart == Apart::No || cx.len() == 0 {
            cx.paint_children(painter);
            return;
        }
        painter.opacity(apart.opacity(), |painter| cx.paint_child(0, painter));
        if cx.len() > 1 {
            cx.paint_child(1, painter);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match self.kind {
            RowKind::Item {
                role,
                position,
                count,
                selected,
                level,
                expanded,
                activates,
                apart,
                tick,
                ..
            } => {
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
                match apart {
                    Apart::Busy => node.set_state(State::Busy),
                    Apart::Ended => {
                        node.set_state(State::Disabled);
                        node.set_description(Text::message("dukui-list-row-ended"));
                    }
                    Apart::No | Apart::Faint => {}
                }
                // A row that has ended says that instead.
                if let Some(tick) = tick.filter(|_| apart != Apart::Ended) {
                    say_tick(node, tick, activates);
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
            RowKind::Header { items, folded, tick } => {
                node.set_heading_level(HEADER_LEVEL);
                if let Some(tick) = tick {
                    say_tick(node, tick, false);
                }
                let held = Text::message("dukui-list-section-items").arg("count", items);
                node.add_to_description([held]);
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
