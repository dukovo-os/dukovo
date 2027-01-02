// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The elements the palette and the shortcuts window are drawn from: a
//! sheet that gives the dialog its width, the dialog, a search field, and
//! a list of entries.
//!
//! Each is a [`Piece`] with its own layout and drawing, since the window's
//! catalog has no control for a search field with a choice list. The host
//! (`palette.rs`) holds the query and the choice and gives these pieces
//! the words already formatted for the person, so a piece never asks a
//! command anything. When a row reads wrong, compare its [`Entry`] with
//! what the host built from `reachable()`.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::BarRoom;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Role, State};
use crate::bar::FOOT;
use crate::controls::look::from_start;
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::host::title_bar::{Room, TITLE};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::window_tree::floating::paint_shadow;

/// The widest the dialog is, in logical pixels.
const DIALOG_WIDTH: f64 = 560.0;

/// How wide the dialog is in a window `window` logical pixels across.
pub(super) fn width(window: f64) -> f64 {
    DIALOG_WIDTH.min((window - 2.0 * MARGIN).max(0.0))
}

/// How far below the window's top the dialog's surface is placed, in a
/// window `window` logical pixels tall.
pub(super) fn top(window: f64) -> f64 {
    (window * TOP).max(MARGIN)
}

/// The room kept between the dialog and the window's edge.
const MARGIN: f64 = 16.0;

/// How far from the window's top the dialog sits, as a fraction of the
/// window's height.
const TOP: f64 = 0.12;

/// Room between the dialog's edge and what it holds, and between its parts.
const PADDING: f64 = 12.0;

/// Room between an entry's edge and its words.
const ENTRY_ACROSS: f64 = 10.0;

/// Room above and below an entry's words.
const ENTRY_DOWN: f64 = 6.0;

/// Room between an entry's label and its keys.
const KEYS_GAP: f64 = 12.0;

/// The corner radius of the dialog, the field and a chosen entry.
const RADIUS: f64 = 8.0;

/// How wide the caret is.
const CARET: f64 = 1.0;

/// One row of the list: what the host formats of a command.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
    /// The command's label.
    pub(super) label: String,
    /// The keys that reach it, as people write them.
    pub(super) keys: String,
    /// What is said after the label: why the command cannot run, or the
    /// controller buttons that reach it.
    pub(super) description: Option<String>,
    /// Whether it is the one Enter runs.
    pub(super) chosen: bool,
    /// Whether it can run now; one that cannot is drawn dim.
    pub(super) available: bool,
}

/// A part of the overlay.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    /// What gives the dialog `width` to be as wide as.
    Sheet { width: f64 },
    /// The dialog, named for the screen reader.
    Dialog(String),
    /// The search field: its name, what was typed, and what shows while
    /// nothing is.
    Field { name: String, query: String, placeholder: String },
    /// The entries' list.
    List(Text),
    /// One command.
    Entry(Entry),
    /// The title of a group of entries.
    Group(String),
    /// What stands in place of a list with no entry.
    Empty(String),
}

impl ElementKind for Piece {
    fn name(&self) -> &'static str {
        "palette"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PieceWidget { piece: self.clone(), lines: Vec::new() })
    }
}

/// The element for `piece` with `children`.
fn node(piece: Piece, children: Vec<Element<()>>) -> Element<()> {
    Element::new(Kind::Widget(Rc::new(piece)), children, false)
}

/// A search field alone, which the emoji picker reads and draws as the
/// palette does.
pub(in crate::host) fn field(name: String, query: String, placeholder: String) -> Element<()> {
    node(Piece::Field { name, query, placeholder }, Vec::new())
}

/// The whole overlay: a sheet holding a dialog of a field and a list, in a
/// window `window` logical pixels across. The field is the sheet's first
/// child's first child, which the surface gives the focus; the list's
/// children are `rows`.
pub(super) fn overlay(window: f64, dialog: String, field: Piece, rows: Vec<Piece>) -> Rc<Node> {
    let list = node(
        Piece::List(Text::message("dukui-palette-results")),
        rows.into_iter().map(|row| node(row, Vec::new())).collect(),
    );
    let dialog = node(Piece::Dialog(dialog), vec![node(field, Vec::new()), list]);
    node(Piece::Sheet { width: width(window) }, vec![dialog]).into_element().node
}

/// `app`, then the dock at the window's foot (`host::dock`) and the notice
/// under both (`host::notices`), in a window whose title bar's `bar` lies
/// over its top rows, or lies above it. The notice is over the app when it
/// is `on_top`. [`put`] adds the title bar's content (`host::title_bar`)
/// and the layers of the surfaces the window's widgets show
/// (`host::surfaces`).
pub(in crate::host) fn framed(
    app: &Rc<Node>,
    dock: Option<Rc<Node>>,
    notice: Option<Rc<Node>>,
    bar: Option<BarRoom>,
    on_top: bool,
) -> Rc<Node> {
    let root = Kind::Widget(Rc::new(RootKind { bar, on_top }));
    let mut root = Element::<()>::new(root, vec![Element::from_rc(Rc::clone(app))], false).node;
    for (slot, node) in [(DOCK, dock), (NOTICE, notice)] {
        if let Some(node) = node {
            put(&mut root, slot, node);
        }
    }
    root
}

/// Puts `node` at `slot` of `root`, whose children end before it. The
/// places between are kept, empty and of no size so that the pointer
/// passes them, so the app's widgets and the layers stay where they are
/// when any of the others comes and goes.
pub(in crate::host) fn put(root: &mut Rc<Node>, slot: usize, node: Rc<Node>) {
    let children = &mut Rc::make_mut(root).children;
    children.resize_with(slot, || Element::<()>::empty().node);
    children.push(node);
}

/// The root of a window's tree, which holds what [`framed`] and [`put`]
/// place.
#[derive(Clone, PartialEq)]
struct RootKind {
    /// The title bar over the window's top rows, if it is shared.
    bar: Option<BarRoom>,
    /// Whether the notice is over the app, and not at the window's foot.
    on_top: bool,
}

impl ElementKind for RootKind {
    fn name(&self) -> &'static str {
        "root"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RootWidget { kind: self.clone() })
    }
}

struct RootWidget {
    kind: RootKind,
}

/// The root's child that is the dock.
pub(in crate::host) const DOCK: usize = 1;

/// The root's child that is the notice.
const NOTICE: usize = 2;

impl AnyWidget for RootWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<RootKind>()
            && *kind != self.kind
        {
            self.kind = kind.clone();
            cx.relayout();
        }
    }

    /// The title bar's content stands on the lower edge of a bar that is
    /// shared, or takes its height from the window's top. The notice takes
    /// its height from the window's foot, or from under the title bar. The
    /// app has the rest, with the dock floating over the middle of its own
    /// foot, or of the foot of the element of it that holds the notes, and
    /// each surface's layer the whole window.
    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let own = |cx: &mut LayoutCx<'_>, index: usize, room: Constraints| {
            if index < cx.len() { cx.measure(index, room.loosen()) } else { Size::default() }
        };
        let right = cx.inherited.direction == Direction::RightToLeft;
        let bar = Room::of(self.kind.bar, cx.env().text_size, room.max.width, right);
        let title = if TITLE < cx.len() { cx.measure(TITLE, bar.room) } else { Size::default() };
        let top = bar.bar.unwrap_or(title.height);
        let notice = own(cx, NOTICE, room);
        let above = room.deflate(0.0, top + notice.height);
        let app = cx.measure(0, above);
        let dock = own(cx, DOCK, above);
        let mut size = Size::new(
            app.width.max(dock.width).max(notice.width),
            top + app.height.max(dock.height) + notice.height,
        );
        for index in TITLE + 1..cx.len() {
            let layer = cx.measure(index, room);
            size = Size::new(size.width.max(layer.width), size.height.max(layer.height));
        }
        let size = room.grow(size);
        let rest = Size::new(size.width, size.height - top - notice.height);
        let (above, notice_top) = if self.kind.on_top {
            (top + notice.height, top)
        } else {
            (top, size.height - notice.height)
        };
        cx.place(0, Point::new(0.0, above), rest);
        if cx.len() > TITLE {
            // A strip starts at the window's top; what is in a bar stands
            // on the bar's lower edge.
            cx.place(TITLE, Point::new(bar.start, top - title.height), title);
        }
        if cx.len() > DOCK {
            let over = cx.place_within(0, |modifiers| modifiers.holds_notes);
            let over = over.unwrap_or(Rect::new(Point::new(0.0, above), rest));
            let across = (over.center().x - dock.width / 2.0).round();
            cx.place(DOCK, Point::new(across, over.bottom() - dock.height - FOOT), dock);
        }
        if cx.len() > NOTICE {
            cx.place(NOTICE, Point::new(size.width - notice.width, notice_top), notice);
        }
        for index in TITLE + 1..cx.len() {
            cx.place(index, Point::new(0.0, 0.0), size);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// A piece's widget: its text, laid out at the last layout.
struct PieceWidget {
    piece: Piece,
    /// The lines the piece draws, in the order its layout made them.
    lines: Vec<Arc<Laid>>,
}

impl AnyWidget for PieceWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(piece) = element.downcast_ref::<Piece>() else { return };
        if *piece != self.piece {
            self.piece = piece.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.lines.clear();
        match self.piece.clone() {
            Piece::Sheet { width } => lay_out_sheet(cx, room, width),
            Piece::Dialog(_) => column(cx, room, PADDING, PADDING),
            Piece::List(_) => column(cx, room, 0.0, 2.0),
            Piece::Field { query, placeholder, .. } => {
                let words = if query.is_empty() { &placeholder } else { &query };
                let width = (room.max.width - 2.0 * ENTRY_ACROSS - CARET).max(0.0);
                let line = cx.line(words, &TextStyle::body(), Some(width));
                let height = line.size().height + 2.0 * ENTRY_DOWN + 2.0;
                self.lines.push(line);
                room.fit(Size::new(room.max.width, height))
            }
            Piece::Entry(entry) => self.lay_out_entry(cx, room, &entry),
            Piece::Group(title) => {
                let line = cx.line(&title, &TextStyle::category(), Some(room.max.width));
                let height = line.size().height + ENTRY_DOWN;
                self.lines.push(line);
                room.fit(Size::new(room.max.width, height))
            }
            Piece::Empty(words) => {
                let width = (room.max.width - 2.0 * ENTRY_ACROSS).max(0.0);
                let line = cx.line(&words, &TextStyle::body(), Some(width));
                let height = line.size().height + 2.0 * ENTRY_DOWN;
                self.lines.push(line);
                room.fit(Size::new(room.max.width, height))
            }
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match &self.piece {
            Piece::Sheet { .. } => cx.paint_children(painter),
            Piece::Dialog(_) => {
                let shape = RoundedRect::new(bounds, RADIUS);
                paint_shadow(cx, painter, bounds, RADIUS);
                painter.fill(&shape, cx.color(Token::Area));
                painter.stroke(
                    &RoundedRect::new(bounds.inset(0.5), RADIUS),
                    cx.color(Token::AreaBorder),
                    &dukui_render::stroke::StrokeStyle::new(1.0),
                );
                cx.paint_children(painter);
            }
            Piece::List(_) | Piece::Empty(_) | Piece::Group(_) => {
                self.paint_plain(cx, painter, bounds);
            }
            Piece::Field { query, .. } => self.paint_field(cx, painter, bounds, query.is_empty()),
            Piece::Entry(entry) => self.paint_entry(cx, painter, bounds, entry),
        }
    }

    fn focus(&self) -> Focus {
        match self.piece {
            Piece::Field { .. } => Focus::Stop,
            _ => Focus::None,
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match &self.piece {
            Piece::Sheet { .. } => {}
            Piece::Dialog(name) => {
                node.set_role(Role::Dialog);
                node.set_name(Text::data(name));
            }
            Piece::List(name) => {
                node.set_role(Role::List);
                node.set_name(name.clone());
            }
            Piece::Field { name, query, .. } => {
                node.set_role(Role::SearchField);
                node.set_name(Text::data(name));
                node.set_value_text(Text::data(query));
            }
            Piece::Entry(entry) => {
                node.set_role(Role::ListItem);
                node.set_name(Text::data(&entry.label));
                if !entry.keys.is_empty() {
                    node.set_shortcut(entry.keys.clone());
                }
                if let Some(description) = &entry.description {
                    node.set_description(Text::data(description));
                    if !entry.available {
                        node.set_disabled(Text::data(description));
                    }
                }
                if entry.chosen {
                    node.set_state(State::Selected);
                }
            }
            Piece::Group(title) => {
                node.set_role(Role::Heading);
                node.set_heading_level(2);
                node.set_name(Text::data(title));
            }
            Piece::Empty(words) => {
                node.set_role(Role::Label);
                node.set_name(Text::data(words));
            }
        }
    }
}

impl PieceWidget {
    /// An entry is its label and its keys on one line, and below them, in
    /// a smaller size, its description.
    fn lay_out_entry(&mut self, cx: &mut LayoutCx<'_>, room: Constraints, entry: &Entry) -> Size {
        let width = room.max.width;
        let inner = (width - 2.0 * ENTRY_ACROSS).max(0.0);
        let keys = (!entry.keys.is_empty())
            .then(|| cx.line(&entry.keys, &TextStyle::caption(), Some(inner * 0.4)));
        let reserved = keys.as_ref().map_or(0.0, |keys| keys.size().width + KEYS_GAP);
        let label = cx.line(&entry.label, &TextStyle::body(), Some((inner - reserved).max(0.0)));
        let mut height = label.size().height;
        self.lines.push(label);
        self.lines.extend(keys);
        if let Some(description) = &entry.description {
            let line = cx.line(description, &TextStyle::caption(), Some(inner));
            height += line.size().height;
            self.lines.push(line);
        }
        room.fit(Size::new(width, height + 2.0 * ENTRY_DOWN))
    }

    fn paint_plain(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        cx.paint_children(painter);
        let Some(line) = self.lines.first() else { return };
        let color = match self.piece {
            Piece::Group(_) => Token::Category,
            _ => Token::Muted,
        };
        let x = from_start(bounds, cx.direction(), ENTRY_ACROSS, line.size().width);
        line.paint(
            painter,
            Point::new(x, bounds.top() + ENTRY_DOWN / 2.0),
            cx.color(color),
            Antialias::Gray,
        );
    }

    fn paint_field(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, empty: bool) {
        painter.fill(&RoundedRect::new(bounds, RADIUS), cx.color(Token::Sunken));
        painter.stroke(
            &RoundedRect::new(bounds.inset(0.5), RADIUS),
            cx.color(Token::Control),
            &dukui_render::stroke::StrokeStyle::new(1.0),
        );
        let Some(line) = self.lines.first() else { return };
        let x = from_start(bounds, cx.direction(), ENTRY_ACROSS, line.size().width);
        let top = bounds.top() + ENTRY_DOWN + 1.0;
        let color = if empty { Token::Muted } else { Token::Text };
        line.paint(painter, Point::new(x, top), cx.color(color), Antialias::Gray);
        // The caret sits at the end of what was typed, or at the start of
        // the placeholder.
        let at = if empty { 0.0 } else { line.size().width };
        let caret = from_start(bounds, cx.direction(), ENTRY_ACROSS + at, CARET);
        let rect = Rect::new(Point::new(caret, top), Size::new(CARET, line.size().height));
        painter.fill(&rect, cx.color(Token::Text));
    }

    fn paint_entry(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        entry: &Entry,
    ) {
        let dim = if entry.available { 1.0 } else { 0.55 };
        painter.opacity(dim, |painter| {
            if entry.chosen {
                painter.fill(&RoundedRect::new(bounds, RADIUS), cx.color(Token::Accent));
            }
            let (main, quiet) = if entry.chosen {
                (Token::OnAccent, Token::OnAccent)
            } else {
                (Token::Text, Token::Muted)
            };
            let direction = cx.direction();
            let mut lines = self.lines.iter();
            let top = bounds.top() + ENTRY_DOWN;
            let mut below = top;
            if let Some(label) = lines.next() {
                let x = from_start(bounds, direction, ENTRY_ACROSS, label.size().width);
                label.paint(painter, Point::new(x, top), cx.color(main), Antialias::Gray);
                below += label.size().height;
            }
            if !entry.keys.is_empty()
                && let Some(keys) = lines.next()
            {
                let start = bounds.width() - ENTRY_ACROSS - keys.size().width;
                let x = from_start(bounds, direction, start, keys.size().width);
                keys.paint(painter, Point::new(x, top), cx.color(quiet), Antialias::Gray);
            }
            if let Some(description) = lines.next() {
                let x = from_start(bounds, direction, ENTRY_ACROSS, description.size().width);
                description.paint(painter, Point::new(x, below), cx.color(quiet), Antialias::Gray);
            }
        });
    }
}

/// The sheet is as wide as `width` and as tall as the dialog it holds.
fn lay_out_sheet(cx: &mut LayoutCx<'_>, room: Constraints, width: f64) -> Size {
    if cx.len() == 0 {
        return room.fit(Size::new(width, 0.0));
    }
    let dialog = cx.measure(
        0,
        Constraints { min: Size::new(width, 0.0), max: Size::new(width, room.max.height) },
    );
    cx.place(0, Point::new(0.0, 0.0), dialog);
    room.fit(dialog)
}

/// Lays the children out one under the other, `padding` from the edge and
/// `gap` apart, each as wide as the room inside the padding.
fn column(cx: &mut LayoutCx<'_>, room: Constraints, padding: f64, gap: f64) -> Size {
    let inner = (room.max.width - 2.0 * padding).max(0.0);
    let mut down = padding;
    for index in 0..cx.len() {
        let size = cx.measure(index, Constraints::width(inner));
        cx.place(index, Point::new(padding, down), size);
        down += size.height + gap;
    }
    let ends = if cx.len() == 0 { 2.0 * padding } else { down - gap + padding };
    room.fit(Size::new(room.max.width, ends))
}
