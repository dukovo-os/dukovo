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

use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::super::look::{from_start, two_stops};
use crate::access::{self, Action, Role, State};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::render::Painter;
use crate::style::{Border, Corner, Elevation, Outline};
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Direction;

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
}

/// The list: its name and what it says of how many it holds, for the
/// screen reader, and the rows that show.
pub(crate) fn list(name: Text, how_many: Text, rows: Vec<Row>, least: f64) -> Rc<Node> {
    let children = rows
        .into_iter()
        .map(|row| Element::<()>::new(Kind::Widget(Rc::new(row)), Vec::new(), false))
        .collect();
    Element::<()>::new(Kind::Widget(Rc::new(ListKind { name, how_many, least })), children, false)
        .border(Border::Strong)
        .shadow(Elevation::Floating)
        .clip(Outline::Rounded(Corner::Field))
        .node
}

#[derive(Clone, PartialEq)]
struct ListKind {
    name: Text,
    how_many: Text,
    /// The width of the box that opened the list, which the list is at
    /// least.
    least: f64,
}

impl ElementKind for ListKind {
    fn name(&self) -> &'static str {
        "choice list"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ListWidget { kind: self.clone() })
    }
}

struct ListWidget {
    kind: ListKind,
}

impl AnyWidget for ListWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ListKind>() else { return };
        if *kind != self.kind {
            self.kind = kind.clone();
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
        for (index, size) in sizes.into_iter().enumerate() {
            let size = Size::new(width - 2.0 * PADDING, size.height);
            cx.place(index, Point::new(PADDING, down), size);
            down += size.height + GAP;
        }
        let height = if cx.len() == 0 { 2.0 * PADDING } else { down - GAP + PADDING };
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(Token::Pane));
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
        Box::new(RowWidget { row: self.clone(), text: None })
    }
}

struct RowWidget {
    row: Row,
    text: Option<Arc<Laid>>,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(row) = element.downcast_ref::<Row>() else { return };
        if row.words != self.row.words {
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
        let available =
            room.max.width.is_finite().then(|| (room.max.width - MARK - ACROSS).max(0.0));
        let laid = cx.line(&self.row.words, &TextStyle::body(), available);
        let size = Size::new(MARK + laid.size().width + ACROSS, laid.size().height + 2.0 * DOWN);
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
        self.paint_icon(cx, painter, bounds);
        let Some(laid) = &self.text else { return };
        let x = from_start(bounds, cx.direction(), MARK, laid.size().width);
        let top = bounds.top() + DOWN;
        laid.paint(painter, Point::new(x, top), cx.color(ink), Antialias::Gray);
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

impl RowWidget {
    /// Draws the row's icon in the room before its words. A name the set
    /// lacks draws nothing: the suggestion's words still read.
    fn paint_icon(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let Some(icon) = self.row.icon.as_ref().and_then(|name| cx.walk.env.icons.get(name)) else {
            return;
        };
        let left = from_start(bounds, cx.direction(), ICON_AT, ICON);
        let top = bounds.top() + ((bounds.height() - ICON) / 2.0).round();
        let place = Rect::new(Point::new(left, top), Size::new(ICON, ICON));
        if cx.direction() == Direction::RightToLeft && icon.mirrors() {
            painter.icon_mirrored(icon, place);
        } else {
            painter.icon(icon, place);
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
