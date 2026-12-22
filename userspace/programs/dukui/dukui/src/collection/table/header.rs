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
use std::sync::Arc;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::geometry::Path;
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use crate::access::{self, Action, Role};
use crate::controls::{look, text};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::format;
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

/// The room of a sort mark's arrow, and from it to the key's place, in
/// logical pixels.
const ARROW: Size = Size::new(9.0, 6.0);
const TO_PLACE: f64 = 2.0;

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
    /// The header of the column `column`, with the title as its child.
    pub(super) fn element<C>(shared: &Rc<Shared>, column: usize) -> Element<C> {
        let kind = HeaderKind {
            shared: Rc::clone(shared),
            column,
            mark: shared.mark(column),
            sortable: shared.sortable(column),
        };
        let title = text(shared.columns[column].title.clone()).single_line().into_element();
        Element::new(Kind::Widget(Rc::new(kind)), vec![title], false)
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
            place: None,
            mark_at: 0.0,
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
    /// The key's place in digits, when there are several.
    place: Option<Arc<Laid>>,
    /// Where the sort mark is, from the cell's start edge.
    mark_at: f64,
    sortable: bool,
    /// While the end edge is held: how far the pointer was inside it when
    /// it was pressed, so the edge stays under the pointer.
    resizing: Option<f64>,
    /// Whether the cell was pressed to sort, and with Shift held.
    pressed: Option<bool>,
}

impl HeaderWidget {
    fn mark_width(&self) -> f64 {
        ARROW.width + self.place.as_ref().map_or(0.0, |place| TO_PLACE + place.size().width)
    }

    /// Paints the sort mark at the cell's end: an arrow that points the way
    /// the column grows, up for the smallest first, and the key's place.
    /// The screen reader hears both in the cell's description.
    fn paint_mark(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, mark: Mark) {
        let (bounds, direction) = (cx.bounds(), cx.direction());
        let start = self.mark_at;
        let arrow = look::from_start(bounds, direction, start, ARROW.width);
        let center = Point::new(arrow + ARROW.width / 2.0, bounds.center().y);
        let (wide, high) = (ARROW.width / 2.0 - 1.0, ARROW.height / 2.0 - 1.0);
        let tip = if mark.descending { high } else { -high };
        let mut path = Path::new();
        path.move_to(Point::new(center.x - wide, center.y - tip));
        path.line_to(Point::new(center.x, center.y + tip));
        path.line_to(Point::new(center.x + wide, center.y - tip));
        painter.stroke(&path, cx.color(Token::Text), &StrokeStyle::new(1.5));
        if let Some(place) = &self.place {
            let size = place.size();
            let left =
                look::from_start(bounds, direction, start + ARROW.width + TO_PLACE, size.width)
                    .round();
            let top = bounds.top() + ((bounds.size.height - size.height) / 2.0).round();
            place.paint(painter, Point::new(left, top), cx.color(Token::Muted), Antialias::Gray);
        }
    }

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
        self.place = self.mark.and_then(|mark| mark.place).map(|(place, _)| {
            let digits = cx.env().text(&format::number(place));
            cx.line(&digits, &TextStyle::caption(), None)
        });
        self.mark_at = (width - padding - self.mark_width()).max(padding);
        let marked = if self.mark.is_some() { self.mark_width() + padding } else { 0.0 };
        let title = cx.measure(0, loose(width - 2.0 * padding - marked));
        let height = title.height.max(cx.token_size("control-size.row"));
        cx.place(0, Point::new(padding, (height - title.height) / 2.0), title);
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
        if let Some(mark) = self.mark {
            self.paint_mark(cx, painter, mark);
        }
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
