// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the find bar is laid out and drawn, and what the reader is told of
//! it.
//!
//! The bar is a box of its own over the text, whose parts stand in rows: the
//! field and the switches, with the count and the arrows at the end; what is
//! wrong with a pattern; the field and the buttons of Replace. Where the
//! editor is too narrow for a row, its switches and buttons go on rows of
//! their own. The parts are placed from the start edge, and mirrored as a
//! whole in a window that reads right to left. When a part is not where its
//! picture is pressed, look at `EditorWidget::lay_out_find`.

use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextAlign, TextStyle};

use super::super::super::frame::{PAD_X, ink, paint_box};
use super::super::super::input::Plain;
use super::super::gutter::KIND;
use super::super::widget::EditorWidget;
use super::{Field, FindBar, Shows};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::controls::look::{
    DIMMED, Emphasis, Face, button_face, control_height, face_ink, paint_cross, paint_triangle,
};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::{AccessCx, LayoutCx, PaintCx};
use crate::window_tree::env::Direction;

/// What kind of part of the editor a part of the bar is, in its key.
pub(in super::super) const BAR: u64 = 3;

/// The part of the bar that says how many matches there are.
const COUNT: u64 = BAR << KIND | 0xFF;

/// The part that says that long matches are left out.
const LEFT_OUT: u64 = BAR << KIND | 0xFE;

/// The room around the bar's parts and between them.
const PAD: f64 = 10.0;
const GAP: f64 = 8.0;

/// The narrowest and the widest the field of what is looked for is.
const LEAST: f64 = 160.0;
const WIDEST: f64 = 320.0;

/// The room beside a button's words.
const BESIDE: f64 = 11.0;

/// A part of the bar that the person uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Part {
    Words,
    Case,
    Whole,
    Pattern,
    Within,
    Previous,
    Next,
    Close,
    With,
    Replace,
    ReplaceAll,
    Line,
    Go,
}

/// Every part, in the order Tab goes through them.
const ALL: [Part; 13] = [
    Part::Words,
    Part::Case,
    Part::Whole,
    Part::Pattern,
    Part::Within,
    Part::Previous,
    Part::Next,
    Part::Close,
    Part::With,
    Part::Replace,
    Part::ReplaceAll,
    Part::Line,
    Part::Go,
];

impl Part {
    fn key(self) -> u64 {
        BAR << KIND | self as u64
    }

    /// The part the reader calls `key`.
    pub(super) fn of_key(key: u64) -> Option<Part> {
        ALL.into_iter().find(|part| part.key() == key)
    }

    pub(super) fn is_switch(self) -> bool {
        matches!(self, Part::Case | Part::Whole | Part::Pattern | Part::Within)
    }

    /// The part's name, for the reader and for its tip.
    pub(super) fn name(self) -> &'static str {
        match self {
            Part::Words => "dukui-find-words",
            Part::Case => "dukui-find-case",
            Part::Whole => "dukui-find-whole",
            Part::Pattern => "dukui-find-pattern",
            Part::Within => "dukui-find-within",
            Part::Previous => "dukui-find-previous",
            Part::Next => "dukui-find-next",
            Part::Close => "dukui-find-close",
            Part::With => "dukui-find-with",
            Part::Replace => "dukui-find-replace",
            Part::ReplaceAll => "dukui-find-replace-all",
            Part::Line => "dukui-find-line",
            Part::Go => "dukui-find-go",
        }
    }
}

/// Where the bar's parts are in the editor.
#[derive(Default)]
pub(super) struct Placed {
    height: f64,
    /// The parts that show, with the words on those that have some.
    parts: Vec<(Part, Rect, Option<Arc<Laid>>)>,
    /// The words beside the parts, and their color.
    words: Vec<(Point, Arc<Laid>, Token)>,
    /// Where the count is.
    count: Rect,
    /// Where it says that matches are left out.
    left_out: Rect,
}

impl Placed {
    /// The place of `part`, when it shows.
    pub(super) fn place(&self, part: Part) -> Option<Rect> {
        self.parts.iter().find(|(one, ..)| *one == part).map(|(_, place, _)| *place)
    }

    /// The part at `point` of the editor.
    pub(super) fn at(&self, point: Point) -> Option<Part> {
        self.parts.iter().find(|(_, place, _)| place.contains(point)).map(|(part, ..)| *part)
    }

    /// The parts that show, in the order Tab goes through them.
    pub(super) fn order(&self) -> Vec<Part> {
        ALL.into_iter().filter(|part| self.place(*part).is_some()).collect()
    }
}

/// Puts parts in rows from the start edge.
struct Rows<'a, 'c> {
    cx: &'a LayoutCx<'c>,
    /// The editor's width, and the room its parts have in it.
    width: f64,
    edge: f64,
    tall: f64,
    x: f64,
    y: f64,
    placed: Placed,
}

impl Rows<'_, '_> {
    /// The room of a row.
    fn room(&self) -> f64 {
        (self.width - 2.0 * self.edge).max(1.0)
    }

    fn text(&self, words: &Text) -> Arc<Laid> {
        self.cx.line(&self.cx.env().text(words), &TextStyle::body(), None)
    }

    fn button(&self, name: &Text) -> (Arc<Laid>, f64) {
        let laid = self.text(name);
        let width = laid.size().width.ceil() + 2.0 * BESIDE;
        (laid, width)
    }

    fn put(&mut self, part: Part, width: f64, words: Option<Arc<Laid>>) {
        let place = Rect::new(Point::new(self.x, self.y), Size::new(width, self.tall));
        self.placed.parts.push((part, place, words));
        self.x += width + GAP;
    }

    /// Puts a button on this row, or on the next where it has no room.
    fn flow(&mut self, part: Part, name: &Text) {
        let (words, width) = self.button(name);
        if self.x > self.edge && self.x + width > self.width - self.edge {
            self.next_row();
        }
        self.put(part, width.min(self.room()), Some(words));
    }

    /// Puts words that do nothing on this row.
    fn say(&mut self, laid: Arc<Laid>, color: Token) {
        let size = laid.size();
        let top = self.y + ((self.tall - size.height) / 2.0).round();
        self.placed.words.push((Point::new(self.x, top), laid, color));
        self.x += size.width.ceil() + GAP;
    }

    /// Puts words under this row, on as many lines as they take. Returns
    /// where they are.
    fn under(&mut self, words: &Text, color: Token) -> Rect {
        let words = self.cx.env().text(words);
        let laid = self.cx.lines(&words, &TextStyle::body(), self.room());
        let place = Rect::new(Point::new(self.edge, self.y + self.tall + GAP / 2.0), laid.size());
        self.y += place.height() + GAP / 2.0;
        self.placed.words.push((place.origin, laid, color));
        place
    }

    fn next_row(&mut self) {
        self.x = self.edge;
        self.y += self.tall + GAP;
    }

    /// The parts where they show in `direction`.
    fn done(mut self, direction: Direction) -> Placed {
        self.placed.height = self.y + self.tall + PAD;
        if direction == Direction::RightToLeft {
            let width = self.width;
            let mirror = |place: &mut Rect| place.origin.x = width - place.right();
            self.placed.parts.iter_mut().for_each(|(_, place, _)| mirror(place));
            mirror(&mut self.placed.count);
            mirror(&mut self.placed.left_out);
            for (at, laid, _) in &mut self.placed.words {
                at.x = width - at.x - laid.size().width;
            }
        }
        self.placed
    }
}

impl EditorWidget {
    /// How tall the bar over the text is.
    pub(in super::super) fn find_height(&self) -> f64 {
        if self.find.shows.is_some() { self.find.placed.height } else { 0.0 }
    }

    /// Lays the bar out over the whole width of the editor.
    pub(in super::super) fn lay_out_find(&mut self, cx: &LayoutCx<'_>) {
        let Some(shows) = self.find.shows else { return };
        let edge = self.edge() + PAD;
        let rows = Rows {
            cx,
            width: self.size.width,
            edge,
            tall: control_height(cx.inherited.tokens, cx.control_size()),
            x: edge,
            y: edge,
            placed: Placed::default(),
        };
        let placed = match shows {
            Shows::Line => self.lay_out_line(rows),
            Shows::Find | Shows::Replace => self.lay_out_search(rows, shows),
        };
        self.find.placed = placed.done(cx.inherited.direction);
        let FindBar { placed, words, with, line, .. } = &mut *self.find;
        for (part, field) in [(Part::Words, words), (Part::With, with), (Part::Line, line)] {
            let Some(place) = placed.place(part) else { continue };
            let high = cx.line("Ag", &TextStyle::body(), None).size().height;
            let top = place.top() + ((place.height() - high) / 2.0).round();
            let view = Rect::new(
                Point::new(place.left() + PAD_X, top),
                Size::new((place.width() - 2.0 * PAD_X).max(1.0), high),
            );
            field.input.lay_out(cx, &field.text, view, false, TextAlign::Start);
        }
    }

    fn lay_out_line<'a, 'c>(&self, mut rows: Rows<'a, 'c>) -> Rows<'a, 'c> {
        let label = rows.text(&Text::message(Part::Line.name()));
        rows.say(label, Token::Text);
        let lines = self.work.lines().len() as f64;
        let of = rows.text(&Text::message("dukui-find-of-lines").arg("count", lines));
        let go = Text::message(Part::Go.name());
        let after = of.size().width.ceil() + rows.button(&go).1 + 2.0 * GAP;
        let width = (rows.width - rows.edge - rows.x - after).clamp(60.0, LEAST);
        rows.put(Part::Line, width, None);
        rows.say(of, Token::Muted);
        rows.flow(Part::Go, &go);
        rows
    }

    fn lay_out_search<'a, 'c>(&self, mut rows: Rows<'a, 'c>, shows: Shows) -> Rows<'a, 'c> {
        let count = self.count_text().map(|count| rows.text(&count));
        // The place keeps the room of the longest it may say, so the arrows
        // stay under the pointer.
        let found = self.find.all.len() as f64;
        let most = Text::message("dukui-find-place").arg("place", found).arg("count", found);
        let counted = count.as_ref().map_or(0.0, |count| {
            count.size().width.max(rows.text(&most).size().width).ceil() + GAP
        });
        let arrow = rows.tall + 6.0;
        let end = counted + 2.0 * (arrow + GAP) + rows.tall;
        let switches = [Part::Case, Part::Whole, Part::Pattern, Part::Within];
        let names = switches.map(|part| Text::message(part.name()));
        let wide: f64 = names.iter().map(|name| rows.button(name).1 + GAP).sum();
        let room = rows.room();
        let one_row = room - end - wide - GAP >= LEAST;
        let field = if one_row {
            (room - end - wide - GAP).min(WIDEST)
        } else {
            (room - end - GAP).max(60.0)
        };
        rows.put(Part::Words, field, None);
        if one_row {
            for (part, name) in switches.iter().zip(&names) {
                rows.flow(*part, name);
            }
        }
        rows.x = (rows.width - rows.edge - end).max(rows.x);
        if let Some(count) = count {
            let start = rows.x;
            rows.x += counted - GAP - count.size().width.ceil();
            rows.placed.count =
                Rect::new(Point::new(start, rows.y), Size::new(counted - GAP, rows.tall));
            rows.say(count, Token::Muted);
        }
        rows.put(Part::Previous, arrow, None);
        rows.put(Part::Next, arrow, None);
        rows.put(Part::Close, rows.tall, None);
        if !one_row {
            rows.next_row();
            for (part, name) in switches.iter().zip(&names) {
                rows.flow(*part, name);
            }
        }
        if let Some(wrong) = self.find.wrong() {
            rows.placed.count = rows.under(&wrong.text(), Token::Bad);
        }
        if let Some(left_out) = self.left_out_text() {
            rows.placed.left_out = rows.under(&left_out, Token::Text);
        }
        if shows == Shows::Replace {
            rows.next_row();
            let replace = Text::message(Part::Replace.name());
            let all = Text::message(Part::ReplaceAll.name()).arg("count", found);
            let buttons = rows.button(&replace).1 + rows.button(&all).1 + 2.0 * GAP;
            let field = if field + buttons <= room { field } else { room };
            rows.put(Part::With, field, None);
            rows.flow(Part::Replace, &replace);
            rows.flow(Part::ReplaceAll, &all);
        }
        rows
    }

    /// Draws the bar in `outer`, the editor's box, `edge` in from it.
    pub(in super::super) fn paint_find(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
        edge: f64,
    ) {
        if self.find.shows.is_none() {
            return;
        }
        let size = Size::new(outer.width() - 2.0 * edge, self.find_height() - edge);
        let ground = Rect::new(Point::new(outer.left() + edge, outer.top() + edge), size);
        painter.fill(&ground, cx.color(Token::Pane));
        let line = Point::new(ground.left(), ground.bottom() - 1.0);
        painter.fill(&Rect::new(line, Size::new(size.width, 1.0)), cx.color(Token::Border));
        let at = |point: Point| Point::new(outer.left() + point.x, outer.top() + point.y);
        for (corner, laid, color) in &self.find.placed.words {
            laid.paint(painter, at(*corner), cx.color(*color), Antialias::Gray);
        }
        for (part, place, words) in &self.find.placed.parts {
            let place = Rect::new(at(place.origin), place.size);
            let focused = self.focused && self.find.at == Some(*part);
            match self.find.field(*part) {
                Some(field) => {
                    let invalid = match part {
                        Part::Words => self.find.wrong().is_some(),
                        Part::Line => self.place_said(&field.text).is_none(),
                        _ => false,
                    };
                    paint_box(cx, painter, place, focused, invalid);
                    let ink = ink(cx, true);
                    if field.text.is_empty() && *part != Part::Line {
                        // What the field is for, until something is in it.
                        let hint = cx.layout_text(
                            &cx.walk.env.text(&Text::message(part.name())),
                            &TextStyle::body(),
                            None,
                        );
                        let left = match cx.direction() {
                            Direction::LeftToRight => place.left() + PAD_X,
                            Direction::RightToLeft => place.right() - PAD_X - hint.width(),
                        };
                        let top = place.top() + ((place.height() - hint.height()) / 2.0).round();
                        painter.clip(&place, |painter| {
                            hint.paint(painter, Point::new(left, top), cx.color(Token::Muted));
                        });
                    }
                    field.input.paint(cx, painter, outer, ink, &Plain, focused);
                }
                None => self.paint_button(cx, painter, *part, place, words.as_deref()),
            }
        }
    }

    fn paint_button(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        part: Part,
        place: Rect,
        words: Option<&Laid>,
    ) {
        let available = self.unavailable(part).is_none();
        let (hovered, pressed) = (self.find.hovered == Some(part), self.find.pressed == Some(part));
        let face = match (available, self.find.is_on(part), hovered && pressed, hovered) {
            (_, true, ..) | (true, _, true, _) => Face::Pressed,
            (true, _, _, true) => Face::Hover,
            _ => Face::Rest,
        };
        let dim = if available { 1.0 } else { DIMMED };
        painter.opacity(dim, |painter| {
            // The cross stands on the bar until the pointer is on it.
            if part != Part::Close || face != Face::Rest {
                button_face(cx, painter, place, face, Emphasis::Plain);
            }
            let ink = face_ink(cx, face, true);
            let middle = place.center();
            match (part, words) {
                (Part::Close, _) => paint_cross(painter, middle, (4.0, 1.5), ink),
                (Part::Previous | Part::Next, _) => {
                    paint_triangle(painter, middle, part == Part::Previous, ink);
                }
                (_, Some(words)) => {
                    let size = words.size();
                    let corner = Point::new(
                        (middle.x - size.width / 2.0).round().max(place.left()),
                        (middle.y - size.height / 2.0).round(),
                    );
                    painter.clip(&place, |painter| {
                        words.paint(painter, corner, ink, Antialias::Gray);
                    });
                }
                (_, None) => {}
            }
        });
        if self.focused && self.find.at == Some(part) {
            let ring = place.inset(-1.0);
            painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
        }
    }

    /// Gives the reader each part of the bar.
    pub(in super::super) fn describe_find(&self, cx: &AccessCx, node: &mut access::Node) {
        if self.find.shows.is_none() {
            return;
        }
        let corner = cx.bounds().origin;
        let on = |place: Rect| {
            Rect::new(Point::new(corner.x + place.left(), corner.y + place.top()), place.size)
        };
        for part in self.find.placed.order() {
            let Some(place) = self.find.placed.place(part) else { continue };
            let mut one = access::Node::default();
            let mut name = Text::message(part.name());
            if part == Part::ReplaceAll {
                name = name.arg("count", self.find.all.len() as f64);
            }
            one.set_name(name);
            if self.find.at == Some(part) {
                one.set_state(State::Focused);
            }
            match self.find.field(part) {
                Some(Field { text, input }) => {
                    one.set_role(Role::TextField);
                    one.set_value_text(Text::data(text));
                    one.add_action(Action::Focus);
                    one.add_action(Action::SetSelection(0..0));
                    if part == Part::Words
                        && let Some(wrong) = self.find.wrong()
                    {
                        one.set_state(State::Invalid);
                        one.set_description(wrong.text());
                    }
                    if part == Part::Line && self.place_said(text).is_none() {
                        one.set_state(State::Invalid);
                        one.set_description(Text::message("dukui-find-no-line"));
                    }
                    input.describe(cx, &mut one, text);
                }
                None => {
                    one.set_role(if part.is_switch() { Role::ToggleButton } else { Role::Button });
                    if self.find.is_on(part) {
                        one.set_state(State::Checked);
                    }
                    match self.unavailable(part) {
                        Some(reason) => one.set_disabled(Text::message(reason)),
                        None => one.add_action(Action::Default),
                    }
                }
            }
            node.add_part(part.key(), on(place), one);
        }
        let count = self.find.wrong().map(|wrong| wrong.text()).or_else(|| self.count_text());
        if self.find.finds()
            && let Some(count) = count
        {
            let mut one = access::Node::default();
            one.set_role(Role::Label);
            one.set_name(count);
            node.add_part(COUNT, on(self.find.placed.count), one);
        }
        if let Some(left_out) = self.left_out_text() {
            let mut one = access::Node::default();
            one.set_role(Role::Label);
            one.set_name(left_out);
            node.add_part(LEFT_OUT, on(self.find.placed.left_out), one);
        }
    }
}
