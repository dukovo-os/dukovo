// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's header row: the header's cells in one node, which the reader
//! hears as the row of column headers above the table's rows (section
//! 13.2 of the design).
//!
//! The table's widget decides the cells' widths, since the list's scroll
//! bar takes room from them, and hands them over in [`Shared`] before it
//! measures the row; the row lays its cells out side by side by them.
//!
//! While the person drags a header, the row draws it under the pointer,
//! over the others, and a line where its column would land.

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Transform, Vector};
use dukui_tokens::Token;

use crate::access::{self, Role};
use crate::controls::look::{self, LookState};
use crate::element::{Element, ElementKind, Kind};
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

use crate::window_tree::env::Direction;

use super::fit::landing;
use super::shared::{Dragged, Shared, Still};

/// How wide the line is that shows where a dragged header lands.
const LANDING: f64 = 2.0;

/// How much of a dragged header shows over those it passes.
const CARRIED: f32 = 0.85;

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
        Box::new(HeadWidget { shared: Rc::clone(&self.shared), still: Still::default() })
    }
}

struct HeadWidget {
    shared: Rc<Shared>,
    /// The header that stays in view as the rows move sideways.
    still: Still,
}

impl HeadWidget {
    /// Paints the header `dragged` where the pointer has it, and the line
    /// between the two headers it would land between.
    fn paint_dragged(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>, dragged: Dragged) {
        let shown = self.shared.arrange();
        let Some(cell) = shown.iter().position(|column| *column == dragged.column) else { return };
        let widths = self.shared.measured().widths;
        let Some(place) = cx.child_place(cell) else { return };
        let (bounds, direction) = (cx.bounds(), cx.direction());
        let others = widths.iter().enumerate().filter(|(at, _)| *at != cell);
        let was = widths[..cell].iter().flatten().count();
        let lands = landing(&widths, cell, dragged.by);
        if lands != was {
            let before: f64 = others.filter_map(|(_, width)| *width).take(lands).sum();
            // The header's own room is still there, before the line when
            // the header moves toward the end.
            let line = before + if lands > was { place.width() } else { 0.0 };
            let left = look::from_start(bounds, direction, line - LANDING / 2.0, LANDING);
            let mark =
                Rect::new(Point::new(left, bounds.top()), Size::new(LANDING, bounds.height()));
            painter.fill(&mark, cx.color(Token::Accent));
        }
        let by = if direction == Direction::RightToLeft { -dragged.by } else { dragged.by };
        painter.transform(Transform::translate(Vector::new(by, 0.0)), |painter| {
            painter.opacity(CARRIED, |painter| {
                painter.fill(&place, cx.color(Token::Area));
                cx.item(painter, LookState { hovered: true, ..LookState::default() }, place);
                cx.paint_child(cell, painter);
            });
        });
    }
}

impl AnyWidget for HeadWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<HeadKind>() else { return };
        self.shared = Rc::clone(&kind.shared);
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let widths = self.shared.measured().widths;
        let (mut left, mut height) = (0.0, 0.0_f64);
        let naming = Shared::naming(&self.shared.arrange());
        let row = widths.iter().flatten().sum();
        self.still = Still::default();
        for (cell, width) in widths.into_iter().enumerate().take(cx.len()) {
            let Some(width) = width else { continue };
            let size = cx.measure(cell, Constraints::width(width));
            let mut at = left;
            if Some(cell) == naming {
                at = self.shared.stays_at(left, width);
                self.still = Still::new(cell, row, (left, at, width), cx.mirrors);
            }
            cx.place(cell, Point::new(at, 0.0), size);
            left += width;
            height = height.max(size.height);
        }
        room.fit(Size::new(left, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.still.paint_cells(cx, painter);
        if let Some(dragged) = self.shared.dragged() {
            self.paint_dragged(cx, painter, dragged);
        }
    }

    fn shows_at(&self, child: usize, at: Point) -> bool {
        self.still.shows_at(child, at)
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Row);
    }
}
