// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list a combo box opens over its window: a pane with a row for each
//! choice that shows, the one the keys are on lit, and the one the box
//! holds marked.
//!
//! The list and its rows only draw and read what the combo box tells them;
//! the box keeps which row is lit and where the list starts, and the
//! window sends it a press on a row as a `PopupEvent` (`host::popup`). A
//! screen reader finds a list with an item for each row that shows, the lit
//! one selected, as it finds a list of suggestions.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, Options, TextStyle};
use dukui_tokens::Token;

use super::super::look::{at_start, from_start, paint_icon, text_options, two_stops};
use crate::access::{self, Action, Role, State};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::render::Painter;
use crate::style::{Border, Corner, Elevation, Outline};
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};

/// How many rows of the list show at once.
pub(crate) const ROWS: usize = 8;

/// Room between the list's edge and its rows, and between two rows.
const PADDING: f64 = 2.0;
const GAP: f64 = 1.0;

/// Room before a row's words, which holds the mark of the chosen one, and
/// at either side of them.
const MARK: f64 = 20.0;
const ACROSS: f64 = 6.0;

/// The side of a row's icon and where it starts, within the room before
/// the words.
const ICON: f64 = 16.0;
const ICON_AT: f64 = 2.0;

/// Room above and below a row's words.
const DOWN: f64 = 3.0;

/// The least room between a row's words and the key at its end.
const KEY_GAP: f64 = 16.0;

/// The icon before a note.
const WARNING: &str = "dialog-warning";

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) words: String,
    /// The name of the icon drawn before the words, which only decorates.
    pub(crate) icon: Option<String>,
    /// The one the keys are on.
    pub(crate) lit: bool,
    /// The one the box holds.
    pub(crate) held: bool,
    /// Its place among all the list holds, from 1, and how many those
    /// are, of which only `ROWS` show; none for a row that stands for no
    /// choice.
    pub(crate) place: Option<(usize, usize)>,
    /// The name of the key that takes it, at its end.
    pub(crate) key: Option<&'static str>,
}

/// The list: its name and what it says of how many it holds, for the
/// screen reader, and the rows that show, under `note` if there is one.
pub(crate) fn list(
    name: Text,
    how_many: Text,
    note: Option<Text>,
    rows: Vec<Row>,
    least: f64,
) -> Rc<Node> {
    let children = rows
        .into_iter()
        .map(|row| Element::<()>::new(Kind::Widget(Rc::new(row)), Vec::new(), false))
        .collect();
    let kind = ListKind { name, how_many, note, least };
    Element::<()>::new(Kind::Widget(Rc::new(kind)), children, false)
        .border(Border::Strong)
        .shadow(Elevation::Floating)
        .clip(Outline::Rounded(Corner::Field))
        .node
}

#[derive(Clone, PartialEq)]
struct ListKind {
    name: Text,
    how_many: Text,
    /// What is said above the rows. The control that shows the list tells
    /// the screen reader of it.
    note: Option<Text>,
    /// The width of the box that opened the list, which the list is at
    /// least.
    least: f64,
}

impl ElementKind for ListKind {
    fn name(&self) -> &'static str {
        "choice list"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ListWidget { kind: self.clone(), note: None })
    }
}

struct ListWidget {
    kind: ListKind,
    /// The note, laid out, and the width it has.
    note: Option<(Arc<Laid>, f64)>,
}

impl AnyWidget for ListWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ListKind>() else { return };
        if *kind != self.kind {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let inner = (room.max.width - 2.0 * PADDING).max(0.0);
        let mut widest = room.min.width.max(self.kind.least);
        let mut sizes = Vec::new();
        for index in 0..cx.len() {
            let size = cx.measure(index, Constraints::loose(Size::new(inner, f64::INFINITY)));
            widest = widest.max(size.width + 2.0 * PADDING);
            sizes.push(size);
        }
        let width = room.fit(Size::new(widest, 0.0)).width;
        let mut down = PADDING;
        self.note = self.kind.note.as_ref().map(|note| {
            let across = (width - 2.0 * PADDING - MARK - ACROSS).max(0.0);
            // It takes as many lines as it needs.
            let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
            let words = cx.env().text(note);
            let style = TextStyle::body();
            let laid = cx.shaper().layout(&words, &style, &options, Some(across), cx.scale());
            (laid, across)
        });
        if let Some((note, _)) = &self.note {
            down += note.size().height + 2.0 * DOWN + GAP;
        }
        for (index, size) in sizes.into_iter().enumerate() {
            let size = Size::new(width - 2.0 * PADDING, size.height);
            cx.place(index, Point::new(PADDING, down), size);
            down += size.height + GAP;
        }
        let height = if down > PADDING { down - GAP + PADDING } else { 2.0 * PADDING };
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Pane));
        if let Some((note, across)) = &self.note {
            let direction = cx.direction();
            let line = Rect::new(
                bounds.origin + Vector::new(PADDING, PADDING + DOWN),
                Size::new(bounds.width() - 2.0 * PADDING, ICON),
            );
            paint_icon(cx, painter, WARNING, at_start(line, direction, ICON_AT, ICON));
            let x = from_start(line, direction, MARK, *across);
            let at = Point::new(x, line.top());
            note.paint(painter, at, cx.color(Token::Text), Antialias::Gray);
        }
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::List);
        node.set_name(self.kind.name.clone());
        node.set_description(self.kind.how_many.clone());
    }
}

impl ElementKind for Row {
    fn name(&self) -> &'static str {
        "choice row"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowWidget { row: self.clone(), text: None, key: None })
    }
}

struct RowWidget {
    row: Row,
    text: Option<Arc<Laid>>,
    key: Option<Arc<Laid>>,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(row) = element.downcast_ref::<Row>() else { return };
        if row.words != self.row.words || row.key != self.row.key {
            cx.relayout();
        } else if row.lit != self.row.lit
            || row.held != self.row.held
            || row.icon != self.row.icon
            || row.place != self.row.place
        {
            cx.repaint();
            cx.accessibility_changed();
        }
        self.row = row.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.key = self.row.key.map(|key| cx.line(key, &TextStyle::caption(), None));
        let key = self.key.as_ref().map_or(0.0, |key| KEY_GAP + key.size().width);
        let available =
            room.max.width.is_finite().then(|| (room.max.width - MARK - key - ACROSS).max(0.0));
        // Isolated, so that a path keeps its slashes where they are in a
        // region that reads the other way.
        let words = format!("\u{2068}{}\u{2069}", self.row.words);
        let laid = cx.line(&words, &TextStyle::body(), available);
        let across = MARK + laid.size().width + key + ACROSS;
        let size = Size::new(across, laid.size().height + 2.0 * DOWN);
        self.text = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.field");
        let colors = match (self.row.held, self.row.lit) {
            (true, _) => Some(("item.selected.1", "item.selected.2", "item.selected.border")),
            (false, true) => Some(("item.hover.1", "item.hover.2", "item.hover.border")),
            (false, false) => None,
        };
        let mut ink = Token::Text;
        if let Some((top, bottom, border)) = colors {
            let outline = RoundedRect::new(bounds, radius);
            if cx.high_contrast() {
                painter.fill(&outline, cx.color(Token::Accent));
                ink = Token::OnAccent;
            } else {
                let paint = two_stops(&bounds, cx.color_named(top), cx.color_named(bottom));
                painter.fill(&outline, paint);
                let edge = RoundedRect::new(bounds.inset(0.5), radius);
                painter.stroke(&edge, cx.color_named(border), &StrokeStyle::new(1.0));
            }
        }
        if self.row.held {
            paint_tick(cx, painter, bounds, ink);
        }
        if let Some(icon) = &self.row.icon {
            paint_icon(cx, painter, icon, at_start(bounds, cx.direction(), ICON_AT, ICON));
        }
        let Some(laid) = &self.text else { return };
        let x = from_start(bounds, cx.direction(), MARK, laid.size().width);
        let top = bounds.top() + DOWN;
        laid.paint(painter, Point::new(x, top), cx.color(ink), Antialias::Gray);
        let Some(key) = &self.key else { return };
        let ink = if ink == Token::Text { Token::Muted } else { ink };
        let across = bounds.width() - ACROSS - key.size().width;
        let x = from_start(bounds, cx.direction(), across, key.size().width);
        let top = bounds.top() + ((bounds.height() - key.size().height) / 2.0).round();
        key.paint(painter, Point::new(x, top), cx.color(ink), Antialias::Gray);
    }

    fn focus(&self) -> Focus {
        Focus::None
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::ListItem);
        node.set_name(Text::data(&self.row.words));
        // A row that stands for no choice has nothing to pick. The press
        // is `host::popup`'s to take, as the pointer's is.
        if let Some((position, count)) = self.row.place {
            node.set_position(position, count);
            node.add_action(Action::Default);
        }
        if self.row.lit {
            node.set_state(State::Selected);
        }
        if self.row.held {
            node.set_state(State::Checked);
        }
    }
}

/// The mark of the row the box holds, in the room before its words.
fn paint_tick(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, ink: Token) {
    let start = from_start(bounds, cx.direction(), 6.0, 9.0);
    let top = bounds.top() + (bounds.height() - 7.0) / 2.0;
    let mut tick = Path::new();
    tick.move_to(Point::new(start, top + 3.5));
    tick.line_to(Point::new(start + 3.0, top + 6.5));
    tick.line_to(Point::new(start + 9.0, top));
    let style = StrokeStyle::new(1.5).cap(Cap::Round).join(Join::Round);
    painter.stroke(&tick, cx.color(ink), &style);
}
