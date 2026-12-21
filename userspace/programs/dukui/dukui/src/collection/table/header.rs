// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's header cells: a column's title and its sort mark, which sort
//! the table when pressed and resize the column when dragged by their end
//! edge (section 13.2 of the design).
//!
//! A cell that sorts is a stop of the keyboard: Enter or Space sorts by its
//! column as a click does, and with Shift as a Shift-click does. The
//! reader gets the cell as a column header that says how the table is
//! sorted by it.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{CursorShape, Key, Named};
use dukui_tokens::Token;

use crate::access::{self, Action, Role};
use crate::controls::text;
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Point, Rect, Size, Space};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Direction;

use super::shared::{Mark, Shared};

/// How wide the strip at a header's end edge is, which resizes the column
/// when pressed, in logical pixels.
const GRIP: f64 = 5.0;

/// How far `x`, measured from the cell's left edge, is from its start
/// edge, which is the right one where text runs from right to left.
fn from_start(x: f64, width: f64, direction: Direction) -> f64 {
    match direction {
        Direction::LeftToRight => x,
        Direction::RightToLeft => width - x,
    }
}

/// A header cell, which a table's element holds before its list.
pub(super) struct HeaderKind {
    shared: Rc<Shared>,
    column: usize,
    mark: Option<Mark>,
    sortable: bool,
}

impl HeaderKind {
    /// The header of the column `column`, with the title and the mark of
    /// the sort as its children.
    pub(super) fn element<C>(shared: &Rc<Shared>, column: usize) -> Element<C> {
        let kind = HeaderKind {
            shared: Rc::clone(shared),
            column,
            mark: shared.mark(column),
            sortable: shared.sortable(column),
        };
        let title = text(shared.columns[column].title.clone()).single_line().into_element();
        let marks = kind.mark.map(|mark| text(arrow(mark)).into_element());
        Element::new(
            Kind::Widget(Rc::new(kind)),
            std::iter::once(title).chain(marks).collect(),
            false,
        )
    }
}

/// What the header shows for a sort key: an arrow, and the key's place
/// when there are several.
fn arrow(mark: Mark) -> String {
    let arrow = if mark.descending { '\u{2193}' } else { '\u{2191}' };
    match mark.place {
        Some((place, _)) => format!("{arrow}{place}"),
        None => arrow.to_string(),
    }
}

impl ElementKind for HeaderKind {
    fn name(&self) -> &'static str {
        "table_header"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(HeaderWidget {
            shared: Rc::clone(&self.shared),
            column: self.column,
            mark: self.mark,
            sortable: self.sortable,
            resizing: None,
            pressed: None,
        })
    }
}

struct HeaderWidget {
    shared: Rc<Shared>,
    column: usize,
    mark: Option<Mark>,
    sortable: bool,
    /// While the end edge is held: how far the pointer was inside it when
    /// it was pressed, so the edge stays under the pointer.
    resizing: Option<f64>,
    /// Whether the cell was pressed to sort, and with Shift held.
    pressed: Option<bool>,
}

impl HeaderWidget {
    /// Sends the command that sorts by the column, if the table sorts.
    fn sort(&self, cx: &mut EventCx<'_>, extend: bool) -> Handled {
        match self.shared.sort_click(self.column, extend) {
            Some(act) => {
                cx.send(act);
                Handled::Yes
            }
            None => Handled::No,
        }
    }

    /// Takes the pointer's moves and its release for the edge held at
    /// `inside` pixels from the pointer. The column's start edge stays
    /// where it is as the column changes, so its width is the pointer's
    /// distance from the start edge and the way it was inside the end.
    fn resized(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent, inside: f64) -> Handled {
        match pointer.phase() {
            PointerPhase::Move => {
                let from_start = from_start(pointer.position().x, cx.size().width, cx.direction());
                if let Some(act) = self.shared.resize(self.column, from_start + inside) {
                    cx.send(act);
                }
                cx.relayout();
            }
            PointerPhase::Up => self.resizing = None,
            _ => {}
        }
        Handled::Yes
    }

    fn pointed(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.phase() == PointerPhase::Cancel {
            // The release never comes, so nothing stays held.
            self.resizing = None;
            self.pressed = None;
            return Handled::Yes;
        }
        if let Some(inside) = self.resizing {
            return self.resized(cx, pointer, inside);
        }
        let at = pointer.position();
        let to_end = cx.size().width - from_start(at.x, cx.size().width, cx.direction());
        let on_edge = to_end <= GRIP;
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                if on_edge {
                    self.resizing = Some(to_end);
                    return Handled::Yes;
                }
                if !self.sortable {
                    return Handled::No;
                }
                self.pressed = Some(pointer.modifiers().shift);
                Handled::Yes
            }
            PointerPhase::Move => {
                if on_edge {
                    cx.set_cursor(CursorShape::ColumnResize);
                }
                Handled::No
            }
            PointerPhase::Up => {
                let inside = Rect::new(Point::new(0.0, 0.0), cx.size()).contains(at);
                match self.pressed.take() {
                    Some(extend) if inside => self.sort(cx, extend),
                    Some(_) => Handled::Yes,
                    None => Handled::No,
                }
            }
            _ => Handled::No,
        }
    }

    fn keyed(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        match key.key() {
            Key::Named(Named::Enter | Named::Space) if self.sortable => {
                self.sort(cx, key.modifiers().shift)
            }
            _ => Handled::No,
        }
    }
}

impl AnyWidget for HeaderWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<HeaderKind>() else { return };
        self.shared = Rc::clone(&kind.shared);
        if kind.mark != self.mark || kind.sortable != self.sortable || kind.column != self.column {
            self.mark = kind.mark;
            self.sortable = kind.sortable;
            self.column = kind.column;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let padding = cx.space(Space::Related);
        let loose = |most: f64| Constraints {
            min: Size::new(0.0, 0.0),
            max: Size::new(most.max(0.0), f64::INFINITY),
        };
        let mark = (cx.len() > 1).then(|| cx.measure(1, loose(width - 2.0 * padding)));
        let marked = mark.map_or(0.0, |mark| mark.width + padding);
        let title = cx.measure(0, loose(width - 2.0 * padding - marked));
        let height = title
            .height
            .max(mark.map_or(0.0, |mark| mark.height))
            .max(cx.token_size("control-size.row"));
        cx.place(0, Point::new(padding, (height - title.height) / 2.0), title);
        if let Some(mark) = mark {
            let left = (width - padding - mark.width).max(padding);
            cx.place(1, Point::new(left, (height - mark.height) / 2.0), mark);
        }
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let bounds = cx.bounds();
        let end = match cx.direction() {
            Direction::LeftToRight => bounds.right() - 1.0,
            Direction::RightToLeft => bounds.left(),
        };
        let edge = Rect::new(
            Point::new(end, bounds.top() + 4.0),
            Size::new(1.0, (bounds.height() - 8.0).max(0.0)),
        );
        painter.fill(&edge, cx.color(Token::Border));
    }

    fn focus(&self) -> Focus {
        if self.sortable { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointed(cx, pointer),
            // A held key sorts once, as a click does.
            Event::Key(key) if key.phase() == KeyPhase::Down => self.keyed(cx, key),
            Event::Action(Action::Default) => self.sort(cx, false),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::ColumnHeader);
        node.set_name(self.shared.columns[self.column].title.clone());
        if let Some(mark) = self.mark {
            let (place, keys) = mark.place.unwrap_or((1, 1));
            let direction = if mark.descending { "descending" } else { "ascending" };
            node.set_description(
                Text::message("dukui-table-sorted")
                    .arg("direction", direction)
                    .arg("place", place)
                    .arg("keys", keys),
            );
        }
        if self.sortable {
            node.add_action(Action::Default);
        }
    }
}
