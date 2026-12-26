// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's header cells: a column's title and its sort mark, which sort
//! the table when pressed, move the column when dragged and resize it when
//! dragged by their end edge (section 13.2 of the design). A double press
//! on that edge makes the column as wide as what it holds.
//!
//! A cell that does something is a stop of the keyboard: Enter or Space
//! sorts by its column as a click does, and with Shift as a Shift-click
//! does; Shift with an arrow resizes the column and Alt with an arrow moves
//! it. A press leaves the keyboard to the rows, which the next keys are for
//! ([`AnyWidget::passes_focus_on`]). The reader gets the cell as a column
//! header that says how the table is sorted by it.
//!
//! What a press became is in [`Held`]: when a header sorts though it was
//! dragged, or does not follow the pointer, read `HeaderWidget::held`.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::Path;
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use crate::access::{self, Action, Role};
use crate::controls::look::{self, LookState};
use crate::controls::text;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::format;
use crate::layout::{Align, Point, Rect, Size, Space};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Direction;

use super::menu;
use super::shared::{Dragged, Mark, Shared};

/// How wide the strip at a header's end edge is, which resizes the column
/// when pressed, in logical pixels.
const GRIP: f64 = 5.0;

/// How far a press moves before it drags the header, in logical pixels.
const DRAG_START: f64 = 4.0;

/// The longest between two presses on an edge that fit the column, in
/// microseconds.
const DOUBLE_PRESS: u64 = 500_000;

/// How much an arrow with Shift held resizes a column, in logical pixels.
const RESIZE_STEP: f64 = 8.0;

/// The room of a sort mark's arrow, and from it to the key's place, in
/// logical pixels.
const ARROW: Size = Size::new(9.0, 6.0);
const TO_PLACE: f64 = 2.0;

/// The room from a title to its sort mark, in logical pixels.
const TO_MARK: f64 = 4.0;

/// The room above and below the title of a quiet header, in logical pixels.
const QUIET_ROOM: f64 = 4.0;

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

/// What the primary button holds of a header.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// The end edge, this far from the pointer, so that it stays under the
    /// pointer.
    Edge { inside: f64 },
    /// The title, pressed at `x` and with Shift held or not: a release
    /// sorts.
    Title { x: f64, extend: bool },
    /// The header, dragged from where it was pressed at `x`.
    Header { x: f64 },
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
        let title = text(shared.columns[column].title.clone()).single_line();
        let title = if shared.is_quiet() { title.caption() } else { title }.into_element();
        let header = Element::new(Kind::Widget(Rc::new(kind)), vec![title], false);
        // The key keeps the focus on the column as it moves.
        menu::offered(header, shared, column).key(column)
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
            natural: 0.0,
            sortable: self.sortable,
            hovered: false,
            held: None,
            edge_pressed: None,
        })
    }
}

pub(super) struct HeaderWidget {
    shared: Rc<Shared>,
    column: usize,
    mark: Option<Mark>,
    /// The key's place in digits, when there are several.
    place: Option<Arc<Laid>>,
    /// Where the sort mark is, from the cell's start edge.
    mark_at: f64,
    /// How wide the cell would have to be to show all of the title.
    natural: f64,
    sortable: bool,
    hovered: bool,
    held: Option<Held>,
    /// When the end edge was last pressed, until a second press.
    edge_pressed: Option<u64>,
}

impl HeaderWidget {
    /// The column, as its place among those declared.
    pub(super) fn column(&self) -> usize {
        self.column
    }

    /// How wide the cell would have to be to show all of the title.
    pub(super) fn natural(&self) -> f64 {
        self.natural
    }

    /// Whether a press on the title or a key does something.
    fn acts(&self) -> bool {
        self.sortable || self.shared.moves()
    }

    fn mark_width(&self) -> f64 {
        ARROW.width + self.place.as_ref().map_or(0.0, |place| TO_PLACE + place.size().width)
    }

    /// Paints the sort mark right after the title: an arrow that points the way
    /// the column grows, up for the smallest first, and the key's place.
    /// The screen reader hears both in the cell's description.
    fn paint_mark(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, mark: Mark) {
        let (bounds, direction) = (cx.bounds(), cx.direction());
        let start = self.mark_at;
        let arrow = look::from_start(bounds, direction, start, ARROW.width);
        let center = Point::new(arrow + ARROW.width / 2.0, bounds.center().y);
        if self.shared.is_quiet() {
            look::paint_triangle(painter, center, !mark.descending, cx.color(Token::Muted));
        } else {
            paint_chevron(painter, center, !mark.descending, cx.color(Token::Text));
        }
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

    /// Sends the command of a change of the columns' layout, or has the
    /// table laid out again when it keeps the layout itself.
    fn changed(cx: &mut EventCx<'_>, act: Option<Act>) -> Handled {
        if let Some(act) = act {
            cx.send(act);
        }
        cx.relayout();
        Handled::Yes
    }

    fn pointed(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let x = from_start(pointer.position().x, cx.size().width, cx.direction());
        let to_end = cx.size().width - x;
        let hovered = !matches!(pointer.phase(), PointerPhase::Leave | PointerPhase::Cancel);
        if self.acts() && hovered != self.hovered {
            self.hovered = hovered;
            cx.repaint();
        }
        match pointer.phase() {
            PointerPhase::Cancel => {
                // The release never comes, so nothing stays held.
                self.let_go(cx);
                Handled::Yes
            }
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                if to_end <= GRIP {
                    return self.edge_down(cx, pointer.time(), to_end);
                }
                if !self.acts() {
                    return Handled::No;
                }
                self.held = Some(Held::Title { x, extend: pointer.modifiers().shift });
                Handled::Yes
            }
            PointerPhase::Move => self.moved(cx, x, to_end),
            PointerPhase::Up => {
                let inside =
                    Rect::new(Point::new(0.0, 0.0), cx.size()).contains(pointer.position());
                self.released(cx, inside)
            }
            _ => Handled::No,
        }
    }

    /// Takes a press on the end edge at `time`: the second of two fits the
    /// column to what it holds.
    fn edge_down(&mut self, cx: &mut EventCx<'_>, time: u64, inside: f64) -> Handled {
        let again = self.edge_pressed.is_some_and(|last| time.saturating_sub(last) <= DOUBLE_PRESS);
        if again {
            self.edge_pressed = None;
            return Self::changed(cx, self.shared.fit_column(self.column));
        }
        self.edge_pressed = Some(time);
        self.held = Some(Held::Edge { inside });
        Handled::Yes
    }

    /// Takes a move of the pointer to `x` from the start edge, `to_end`
    /// from the end edge.
    fn moved(&mut self, cx: &mut EventCx<'_>, x: f64, to_end: f64) -> Handled {
        match self.held {
            // The column's start edge stays where it is as the column
            // changes, so its width is the pointer's distance from it and
            // the way it was inside the end.
            Some(Held::Edge { inside }) => {
                // A drag of the edge is no press to pair with the next.
                self.edge_pressed = None;
                Self::changed(cx, self.shared.resize(self.column, x + inside))
            }
            Some(Held::Title { x: from, .. }) => {
                if self.shared.moves() && (x - from).abs() >= DRAG_START {
                    self.held = Some(Held::Header { x: from });
                    self.drag_to(cx, x - from);
                }
                Handled::Yes
            }
            Some(Held::Header { x: from }) => {
                self.drag_to(cx, x - from);
                Handled::Yes
            }
            None => {
                if to_end <= GRIP {
                    cx.set_cursor(CursorShape::ColumnResize);
                }
                Handled::No
            }
        }
    }

    fn drag_to(&self, cx: &mut EventCx<'_>, by: f64) {
        self.shared.set_dragged(Some(Dragged { column: self.column, by }));
        cx.repaint();
    }

    fn released(&mut self, cx: &mut EventCx<'_>, inside: bool) -> Handled {
        match self.held.take() {
            Some(Held::Title { extend, .. }) if inside => self.sort(cx, extend),
            Some(Held::Header { .. }) => {
                let act = self.shared.dragged().and_then(|to| self.shared.drop_header(to));
                self.let_go(cx);
                if let Some(act) = act {
                    cx.send(act);
                }
                Handled::Yes
            }
            Some(Held::Edge { .. } | Held::Title { .. }) => Handled::Yes,
            None => Handled::No,
        }
    }

    /// Holds nothing any more.
    fn let_go(&mut self, cx: &mut EventCx<'_>) {
        self.held = None;
        if self.shared.dragged().is_some() {
            self.shared.set_dragged(None);
            cx.repaint();
        }
    }

    fn keyed(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let modifiers = key.modifiers();
        let to_end = match (key.key(), cx.direction()) {
            (Key::Named(Named::Enter | Named::Space), _) if self.sortable => {
                // A held key sorts once, as a click does.
                return match key.phase() {
                    KeyPhase::Down => self.sort(cx, modifiers.shift),
                    _ => Handled::No,
                };
            }
            (Key::Named(Named::Escape), _) if self.held.is_some() => {
                self.let_go(cx);
                return Handled::Yes;
            }
            (Key::Named(Named::Right), Direction::LeftToRight)
            | (Key::Named(Named::Left), Direction::RightToLeft) => true,
            (Key::Named(Named::Left | Named::Right), _) => false,
            _ => return Handled::No,
        };
        if key.phase() == KeyPhase::Up || modifiers.control {
            return Handled::No;
        }
        match (modifiers.shift, modifiers.alt) {
            (true, false) => {
                let step = if to_end { RESIZE_STEP } else { -RESIZE_STEP };
                Self::changed(cx, self.shared.resize(self.column, cx.size().width + step))
            }
            (false, true) if self.shared.moves() => {
                if let Some(act) = self.shared.step_header(self.column, to_end) {
                    cx.send(act);
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl AnyWidget for HeaderWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<HeaderKind>() else { return };
        if !Rc::ptr_eq(&self.shared, &kind.shared) {
            // A header the person drags stays in hand through a new view.
            if matches!(self.held, Some(Held::Header { .. })) {
                kind.shared.set_dragged(self.shared.dragged());
            }
            self.shared = Rc::clone(&kind.shared);
        }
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
        let marked = if self.mark.is_some() { self.mark_width() + TO_MARK } else { 0.0 };
        let inner = (width - 2.0 * padding - marked).max(0.0);
        let title = cx.measure(0, loose(inner));
        let own = if title.width < inner {
            title.width
        } else {
            cx.measure(0, loose(f64::INFINITY)).width
        };
        self.natural = own.ceil() + marked + 2.0 * padding;
        let start = match self.shared.columns[self.column].align {
            Align::End => width - padding - marked - title.width,
            Align::Center => (width - marked - title.width) / 2.0,
            Align::Start | Align::Stretch | Align::Baseline => padding,
        };
        self.mark_at = start + title.width + TO_MARK;
        let around = if self.shared.is_quiet() { 2.0 * QUIET_ROOM } else { 0.0 };
        let height = (title.height + around).max(cx.token_size("control-size.row"));
        cx.place(0, Point::new(start, ((height - title.height) / 2.0).round()), title);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.hovered && self.held.is_none() {
            let ground = cx.bounds().inset(1.0);
            cx.item(painter, LookState { hovered: true, ..LookState::default() }, ground);
        }
        cx.paint_children(painter);
        if let Some(mark) = self.mark {
            self.paint_mark(cx, painter, mark);
        }
    }

    fn focus(&self) -> Focus {
        if self.acts() { Focus::Stop } else { Focus::None }
    }

    fn passes_focus_on(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointed(cx, pointer),
            Event::Key(key) => self.keyed(cx, key),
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

/// The mark of a sorted column with its middle at `center`: it points `up`
/// for a rising order.
fn paint_chevron(painter: &mut Painter<'_>, center: Point, up: bool, ink: Color) {
    let (wide, high) = (ARROW.width / 2.0 - 1.0, ARROW.height / 2.0 - 1.0);
    let tip = if up { -high } else { high };
    let mut path = Path::new();
    path.move_to(Point::new(center.x - wide, center.y - tip));
    path.line_to(Point::new(center.x, center.y + tip));
    path.line_to(Point::new(center.x + wide, center.y - tip));
    painter.stroke(&path, ink, &StrokeStyle::new(1.5));
}
