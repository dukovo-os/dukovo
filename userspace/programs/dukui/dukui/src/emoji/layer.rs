// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The elements the picker is drawn from: a transparent backdrop that
//! holds the panel beside its anchor, the panel, a row of skin tones, and
//! the lines of the list, each holding cells.
//!
//! The panel's search field is the command palette's (`host::palette`),
//! given to [`overlay`] by the host, so both read and draw alike. Each
//! cell is a widget of its own so that the screen reader reads every
//! emoji by its name and the pointer finds the one under it; the host
//! hands these pieces the words already formatted for the person.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::picker::COLUMNS;
use crate::Text;
use crate::access::{self, Role, State};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::render::Painter;
use crate::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx, UpdateCx,
    Widget,
};
use crate::window_tree::env::Direction;

/// How wide and tall a cell is, in logical pixels.
const CELL: f64 = 38.0;

/// The size a cell's emoji is drawn at.
const EMOJI: f32 = 24.0;

/// How wide and tall a skin tone's swatch is.
const SWATCH: f64 = 30.0;

/// Room between the panel's edge and what it holds, and between its parts.
const PADDING: f64 = 10.0;

/// Room between the anchor and the panel.
const ANCHOR_GAP: f64 = 6.0;

/// The room kept between the panel and the window's edge.
const MARGIN: f64 = 8.0;

/// Room above and below a title's words.
const TITLE_DOWN: f64 = 4.0;

/// The corner radius of the panel and of a chosen cell.
const RADIUS: f64 = 8.0;

/// How wide the panel is: [`COLUMNS`] cells between its padding.
const PANEL_WIDTH: f64 = COLUMNS as f64 * CELL + 2.0 * PADDING;

/// An emoji or a symbol as it is shown: what is drawn, the name the
/// screen reader reads, and whether it is the choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Glyph {
    pub(crate) text: String,
    pub(crate) name: String,
    pub(crate) chosen: bool,
}

/// What a line of the list holds.
pub(crate) enum ListLine {
    /// A section's title.
    Title(String),
    /// Cells, side by side.
    Cells(Vec<Glyph>),
    /// What stands in place of a list with no cell.
    Empty(String),
}

/// A part of the overlay.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    /// The window's transparent ground, which puts the panel beside
    /// `anchor`, a rectangle of the window in logical pixels.
    Backdrop { anchor: Rect },
    /// The panel, named for the screen reader.
    Panel(String),
    /// The row of skin tones, named for the screen reader.
    Tones(String),
    /// One skin tone, drawn as an emoji of that tone.
    Tone(Glyph),
    /// The lines of the list.
    List,
    /// A section's title.
    Title(String),
    /// A line of cells.
    Line,
    /// One emoji or symbol.
    Cell(Glyph),
    /// What stands in place of a list with no cell.
    Empty(String),
}

impl ElementKind for Piece {
    fn name(&self) -> &'static str {
        "emoji picker"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn Widget> {
        Box::new(PieceWidget { piece: self.clone(), lines: Vec::new() })
    }
}

fn node(piece: Piece, children: Vec<Element<()>>) -> Element<()> {
    Element::new(Kind::Widget(Rc::new(piece)), children, false)
}

/// The whole overlay: a backdrop holding a panel of `field`, a row of
/// `tones` and the `lines` of the list. The field is the panel's first
/// child, which the host gives the focus.
pub(crate) fn overlay(
    anchor: Rect,
    names: (String, String),
    field: Element<()>,
    tones: Vec<Glyph>,
    lines: Vec<ListLine>,
) -> Rc<Node> {
    let (panel, tones_name) = names;
    let swatches = tones.into_iter().map(|tone| node(Piece::Tone(tone), Vec::new())).collect();
    let lines = lines
        .into_iter()
        .map(|line| match line {
            ListLine::Title(title) => node(Piece::Title(title), Vec::new()),
            ListLine::Empty(words) => node(Piece::Empty(words), Vec::new()),
            ListLine::Cells(cells) => {
                let cells = cells.into_iter().map(|cell| node(Piece::Cell(cell), Vec::new()));
                node(Piece::Line, cells.collect())
            }
        })
        .collect();
    let panel = node(
        Piece::Panel(panel),
        vec![field, node(Piece::Tones(tones_name), swatches), node(Piece::List, lines)],
    );
    node(Piece::Backdrop { anchor }, vec![panel]).into_element().node
}

/// Where a panel of `panel` size goes in a window of `window` size, beside
/// `anchor`: under it, or over it when there is no room under, and from its
/// start edge, which is its right edge when `reading_left`; the window's
/// edge, less the margin, holds it in the end.
pub(crate) fn place(anchor: Rect, panel: Size, window: Size, reading_left: bool) -> Point {
    let under = anchor.bottom() + ANCHOR_GAP;
    let over = anchor.top() - ANCHOR_GAP - panel.height;
    let down =
        if under + panel.height + MARGIN <= window.height || over < MARGIN { under } else { over };
    let across = if reading_left { anchor.right() - panel.width } else { anchor.left() };
    let most = |window: f64, panel: f64| (window - panel - MARGIN).max(MARGIN);
    Point::new(
        across.clamp(MARGIN, most(window.width, panel.width)),
        down.clamp(MARGIN, most(window.height, panel.height)),
    )
}

/// A piece's widget: its text, laid out at the last layout.
struct PieceWidget {
    piece: Piece,
    /// The lines the piece draws.
    lines: Vec<Arc<Laid>>,
}

impl Widget for PieceWidget {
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
            Piece::Backdrop { anchor } => lay_out_backdrop(cx, room, anchor),
            Piece::Panel(_) => column(cx, room, PADDING, PADDING),
            Piece::List => column(cx, room, 0.0, 0.0),
            Piece::Tones(_) => side_by_side(cx, room, SWATCH),
            Piece::Line => side_by_side(cx, room, (room.max.width / COLUMNS as f64).min(CELL)),
            Piece::Tone(glyph) | Piece::Cell(glyph) => self.lay_out_glyph(cx, room, &glyph.text),
            Piece::Title(title) => {
                let line = cx.line(&title, &TextStyle::category(), Some(room.max.width));
                let height = line.size().height + TITLE_DOWN;
                self.lines.push(line);
                room.fit(Size::new(room.max.width, height))
            }
            Piece::Empty(words) => {
                let line = cx.line(&words, &TextStyle::body(), Some(room.max.width));
                let height = line.size().height + 2.0 * TITLE_DOWN;
                self.lines.push(line);
                room.fit(Size::new(room.max.width, height))
            }
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match &self.piece {
            Piece::Backdrop { .. } | Piece::Tones(_) | Piece::List | Piece::Line => {
                cx.paint_children(painter);
            }
            Piece::Panel(_) => {
                painter.fill(&RoundedRect::new(bounds, RADIUS), cx.color(Token::Area));
                painter.stroke(
                    &RoundedRect::new(bounds.inset(0.5), RADIUS),
                    cx.color(Token::AreaBorder),
                    &StrokeStyle::new(1.0),
                );
                cx.paint_children(painter);
            }
            Piece::Tone(glyph) | Piece::Cell(glyph) => self.paint_glyph(cx, painter, glyph),
            Piece::Title(_) | Piece::Empty(_) => {
                let (color, down) = match self.piece {
                    Piece::Title(_) => (Token::Category, TITLE_DOWN / 2.0),
                    _ => (Token::Muted, TITLE_DOWN),
                };
                let Some(line) = self.lines.first() else { return };
                line.paint(
                    painter,
                    Point::new(bounds.left(), bounds.top() + down),
                    cx.color(color),
                    Antialias::Gray,
                );
            }
        }
    }

    fn focus(&self) -> Focus {
        Focus::None
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match &self.piece {
            Piece::Backdrop { .. } | Piece::Line => {}
            Piece::Panel(name) => {
                node.set_role(Role::Dialog);
                node.set_name(Text::data(name));
            }
            Piece::Tones(name) => {
                node.set_role(Role::RadioGroup);
                node.set_name(Text::data(name));
            }
            Piece::Tone(glyph) => {
                node.set_role(Role::RadioButton);
                node.set_name(Text::data(&glyph.name));
                if glyph.chosen {
                    node.set_state(State::Checked);
                }
            }
            Piece::List => node.set_role(Role::List),
            Piece::Cell(glyph) => {
                node.set_role(Role::ListItem);
                node.set_name(Text::data(&glyph.name));
                if glyph.chosen {
                    node.set_state(State::Selected);
                }
            }
            Piece::Title(title) => {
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
    /// A cell or a swatch is the square its line gives it, with its glyph
    /// in the middle.
    fn lay_out_glyph(&mut self, cx: &mut LayoutCx<'_>, room: Constraints, text: &str) -> Size {
        self.lines.push(cx.line(text, &TextStyle::body().size(EMOJI), None));
        room.min
    }

    fn paint_glyph(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, glyph: &Glyph) {
        let bounds = cx.bounds();
        let ink = if glyph.chosen {
            painter.fill(&RoundedRect::new(bounds, RADIUS), cx.color(Token::Accent));
            Token::OnAccent
        } else {
            Token::Text
        };
        let Some(line) = self.lines.first() else { return };
        let size = line.size();
        let origin = Point::new(
            bounds.left() + (bounds.width() - size.width) / 2.0,
            bounds.top() + (bounds.height() - size.height) / 2.0,
        );
        line.paint(painter, origin, cx.color(ink), Antialias::Gray);
    }
}

/// The backdrop takes the whole window and puts its panel beside `anchor`.
fn lay_out_backdrop(cx: &mut LayoutCx<'_>, room: Constraints, anchor: Rect) -> Size {
    let size = room.fit(Size::new(room.max.width, room.max.height));
    if cx.len() == 0 {
        return size;
    }
    let width = PANEL_WIDTH.min((size.width - 2.0 * MARGIN).max(0.0));
    let height = (size.height - 2.0 * MARGIN).max(0.0);
    let panel =
        cx.measure(0, Constraints { min: Size::new(width, 0.0), max: Size::new(width, height) });
    let reading_left = cx.inherited.direction == Direction::RightToLeft;
    let at = place(anchor, panel, size, reading_left);
    cx.keep_places();
    cx.place(0, at, panel);
    size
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

/// Lays the children out side by side from the start, each `side` wide and
/// tall: a line of cells is narrower than its room when the window is.
fn side_by_side(cx: &mut LayoutCx<'_>, room: Constraints, side: f64) -> Size {
    let square = Constraints { min: Size::new(side, side), max: Size::new(side, side) };
    for index in 0..cx.len() {
        let size = cx.measure(index, square);
        cx.place(index, Point::new(side * index as f64, 0.0), size);
    }
    room.fit(Size::new(room.max.width, side))
}
