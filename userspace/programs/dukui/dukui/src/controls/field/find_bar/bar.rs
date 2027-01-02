// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the find bar is laid out and drawn, and what the reader is told of
//! it.
//!
//! The bar is a box of its own over the text, whose parts stand in rows: the
//! field and the switches, with the count and the arrows at the end; what is
//! wrong with a pattern; the field and the buttons of Replace. Where the
//! widget is too narrow for a row, its switches and buttons go on rows of
//! their own. The parts are placed from the start edge, and mirrored as a
//! whole in a window that reads right to left. When a part is not where its
//! picture is pressed, look at [`lay_out`].

use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextAlign, TextStyle};

use super::super::frame::{PAD_X, ink, paint_box};
use super::super::input::Plain;
use super::{Field, FindBar, Searchable, Shows, Tally};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::controls::look::{
    DIMMED, Emphasis, Face, button_face, control_height, face_ink, paint_cross, paint_triangle,
};
use crate::render::Painter;
use crate::style::{Scheme, Token};
use crate::widget::{AccessCx, LayoutCx, PaintCx};
use crate::window_tree::env::Direction;

/// What the keys of the bar's parts begin with. No other part of a widget
/// that has the bar has a key like it.
const BAR: u64 = 3 << 60;

/// The part of the bar that says how many matches there are.
const COUNT: u64 = BAR | 0xFF;

/// The part that says that long matches are left out.
const LEFT_OUT: u64 = BAR | 0xFE;

/// The room around the bar's parts and between them.
const PAD: f64 = 10.0;
const GAP: f64 = 8.0;

/// The narrowest and the widest the field of what is looked for is.
const LEAST: f64 = 160.0;
const WIDEST: f64 = 320.0;

/// The room beside a button's words.
const BESIDE: f64 = 11.0;

/// How much of its color the ground of a match has.
const FOUND: f32 = 0.3;

/// The corner of the box around a match.
const BOX_RADIUS: f64 = 2.0;

/// A part of the bar that the person uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::controls) enum Part {
    Words,
    Case,
    Whole,
    Pattern,
    /// Looks in what was selected alone.
    Within,
    /// Looks in what changed alone.
    Changes,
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
const ALL: [Part; 14] = [
    Part::Words,
    Part::Case,
    Part::Whole,
    Part::Pattern,
    Part::Within,
    Part::Changes,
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
        BAR | self as u64
    }

    /// The part the reader calls `key`.
    pub(super) fn of_key(key: u64) -> Option<Part> {
        ALL.into_iter().find(|part| part.key() == key)
    }

    pub(super) fn is_switch(self) -> bool {
        matches!(self, Part::Case | Part::Whole | Part::Pattern | Part::Within | Part::Changes)
    }

    /// The part's name, for the reader and for its tip.
    pub(super) fn name(self) -> &'static str {
        match self {
            Part::Words => "dukui-find-words",
            Part::Case => "dukui-find-case",
            Part::Whole => "dukui-find-whole",
            Part::Pattern => "dukui-find-pattern",
            Part::Within => "dukui-find-within",
            Part::Changes => "dukui-find-changes",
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

/// Where the bar's parts are in the widget.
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

    /// The part at `point` of the widget.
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
    /// The widget's width, and how far from its edge the parts are.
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

impl FindBar {
    /// How tall the bar over the text is.
    pub(in crate::controls) fn height(&self) -> f64 {
        if self.shows.is_some() { self.placed.height } else { 0.0 }
    }
}

/// Lays the bar out over the whole width of the widget.
pub(in crate::controls) fn lay_out(over: &mut impl Searchable, cx: &LayoutCx<'_>) {
    let bar = over.find_bar();
    let Some(shows) = bar.shows else { return };
    let (width, edge) = over.bar_room();
    let edge = edge + PAD;
    let rows = Rows {
        cx,
        width,
        edge,
        tall: control_height(cx.inherited.tokens, cx.control_size()),
        x: edge,
        y: edge,
        placed: Placed::default(),
    };
    let placed = match shows {
        Shows::Line => lay_out_line(bar, rows),
        Shows::Find | Shows::Replace => lay_out_search(over, rows, shows),
    };
    let bar = over.find_bar_mut();
    bar.placed = placed.done(cx.inherited.direction);
    let FindBar { placed, words, with, line, .. } = bar;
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

fn lay_out_line<'a, 'c>(bar: &FindBar, mut rows: Rows<'a, 'c>) -> Rows<'a, 'c> {
    let label = rows.text(&Text::message(Part::Line.name()));
    rows.say(label, Token::Text);
    let of = rows.text(&Text::message("dukui-find-of-lines").arg("count", bar.lines as f64));
    let go = Text::message(Part::Go.name());
    let after = of.size().width.ceil() + rows.button(&go).1 + 2.0 * GAP;
    let width = (rows.width - rows.edge - rows.x - after).clamp(60.0, LEAST);
    rows.put(Part::Line, width, None);
    rows.say(of, Token::Muted);
    rows.flow(Part::Go, &go);
    rows
}

fn lay_out_search<'a, 'c>(
    over: &impl Searchable,
    mut rows: Rows<'a, 'c>,
    shows: Shows,
) -> Rows<'a, 'c> {
    let (bar, tally) = (over.find_bar(), over.tally());
    let count = bar.count_text(&tally).map(|count| rows.text(&count));
    // The place keeps the room of the longest it may say, so the arrows
    // stay under the pointer.
    let found = tally.count as f64;
    let most = Text::message("dukui-find-place").arg("place", found).arg("count", found);
    let counted = count
        .as_ref()
        .map_or(0.0, |count| count.size().width.max(rows.text(&most).size().width).ceil() + GAP);
    let arrow = rows.tall + 6.0;
    let end = counted + 2.0 * (arrow + GAP) + rows.tall;
    let switches = [Part::Case, Part::Whole, Part::Pattern, over.only_in().0];
    let names = switches.map(|part| Text::message(part.name()));
    let wide: f64 = names.iter().map(|name| rows.button(name).1 + GAP).sum();
    let room = rows.room();
    let one_row = room - end - wide - GAP >= LEAST;
    let field =
        if one_row { (room - end - wide - GAP).min(WIDEST) } else { (room - end - GAP).max(60.0) };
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
    if let Some(wrong) = bar.wrong() {
        rows.placed.count = rows.under(&wrong.text(), Token::Bad);
    }
    if let Some(left_out) = bar.left_out_text(&tally) {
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

/// Draws the bar in `outer`, the widget's box, `edge` in from it.
pub(in crate::controls) fn paint(
    over: &impl Searchable,
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    outer: Rect,
    edge: f64,
) {
    let bar = over.find_bar();
    if bar.shows.is_none() {
        return;
    }
    let (tally, has_keyboard) = (over.tally(), over.has_keyboard());
    let size = Size::new(outer.width() - 2.0 * edge, bar.height() - edge);
    let ground = Rect::new(Point::new(outer.left() + edge, outer.top() + edge), size);
    painter.fill(&ground, cx.color(Token::Pane));
    let line = Point::new(ground.left(), ground.bottom() - 1.0);
    painter.fill(&Rect::new(line, Size::new(size.width, 1.0)), cx.color(Token::Border));
    let at = |point: Point| Point::new(outer.left() + point.x, outer.top() + point.y);
    for (corner, laid, color) in &bar.placed.words {
        laid.paint(painter, at(*corner), cx.color(*color), Antialias::Gray);
    }
    for (part, place, words) in &bar.placed.parts {
        let place = Rect::new(at(place.origin), place.size);
        let focused = has_keyboard && bar.at == Some(*part);
        match bar.field(*part) {
            Some(field) => {
                let invalid = match part {
                    Part::Words => bar.wrong().is_some(),
                    Part::Line => over.why_not(Part::Go).is_some(),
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
            None => {
                let look = Look {
                    available: unavailable(over, &tally, *part).is_none(),
                    on: is_on(over, *part),
                    focused,
                };
                paint_button(bar, (cx, &mut *painter), *part, (place, words.as_deref()), look);
            }
        }
    }
}

/// How a button of the bar is now.
struct Look {
    available: bool,
    on: bool,
    focused: bool,
}

fn paint_button(
    bar: &FindBar,
    (cx, painter): (&PaintCx<'_>, &mut Painter<'_>),
    part: Part,
    (place, words): (Rect, Option<&Laid>),
    Look { available, on, focused }: Look,
) {
    let (hovered, pressed) = (bar.hovered == Some(part), bar.pressed == Some(part));
    let face = match (available, on, hovered && pressed, hovered) {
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
    if focused {
        let ring = place.inset(-1.0);
        painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
    }
}

/// Gives the reader each part of the bar.
pub(in crate::controls) fn describe(
    over: &impl Searchable,
    cx: &AccessCx,
    node: &mut access::Node,
) {
    let (bar, tally) = (over.find_bar(), over.tally());
    if bar.shows.is_none() {
        return;
    }
    let corner = cx.bounds().origin;
    let on = |place: Rect| {
        Rect::new(Point::new(corner.x + place.left(), corner.y + place.top()), place.size)
    };
    for part in bar.placed.order() {
        let Some(place) = bar.placed.place(part) else { continue };
        let mut one = access::Node::default();
        let mut name = Text::message(part.name());
        if part == Part::ReplaceAll {
            name = name.arg("count", tally.count as f64);
        }
        one.set_name(name);
        if bar.at == Some(part) {
            one.set_state(State::Focused);
        }
        match bar.field(part) {
            Some(Field { text, input }) => {
                one.set_role(Role::TextField);
                one.set_value_text(Text::data(text));
                one.add_action(Action::Focus);
                one.add_action(Action::SetSelection(0..0));
                if part == Part::Words
                    && let Some(wrong) = bar.wrong()
                {
                    one.set_state(State::Invalid);
                    one.set_description(wrong.text());
                }
                if part == Part::Line && over.why_not(Part::Go).is_some() {
                    one.set_state(State::Invalid);
                    one.set_description(Text::message("dukui-find-no-line"));
                }
                input.describe(cx, &mut one, text);
            }
            None => {
                one.set_role(if part.is_switch() { Role::ToggleButton } else { Role::Button });
                if is_on(over, part) {
                    one.set_state(State::Checked);
                }
                match unavailable(over, &tally, part) {
                    Some(reason) => one.set_disabled(Text::message(reason)),
                    None => one.add_action(Action::Default),
                }
            }
        }
        node.add_part(part.key(), on(place), one);
    }
    let count = bar.wrong().map(|wrong| wrong.text()).or_else(|| bar.count_text(&tally));
    if bar.finds()
        && let Some(count) = count
    {
        let mut one = access::Node::default();
        one.set_role(Role::Label);
        one.set_name(count);
        node.add_part(COUNT, on(bar.placed.count), one);
    }
    if let Some(left_out) = bar.left_out_text(&tally) {
        let mut one = access::Node::default();
        one.set_role(Role::Label);
        one.set_name(left_out);
        node.add_part(LEFT_OUT, on(bar.placed.left_out), one);
    }
}

/// Why `part` cannot be used now.
pub(super) fn unavailable(
    over: &impl Searchable,
    tally: &Tally,
    part: Part,
) -> Option<&'static str> {
    match part {
        Part::Previous | Part::Next => tally.none(),
        Part::Words | Part::Case | Part::Whole | Part::Pattern | Part::Close => None,
        part => over.why_not(part),
    }
}

/// Whether `part` is a switch that is on.
fn is_on(over: &impl Searchable, part: Part) -> bool {
    let query = &over.find_bar().query;
    match part {
        Part::Case => query.case,
        Part::Whole => query.whole,
        Part::Pattern => query.pattern,
        part => over.only_in() == (part, true),
    }
}

/// Marks a match that is at `place` in the text, behind its letters.
pub(in crate::controls) fn mark_find(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
    let highlight = cx.color(Token::Highlight);
    if !cx.high_contrast() {
        painter.fill(&RoundedRect::new(place, BOX_RADIUS), highlight.with_alpha(FOUND));
    }
    let edge = RoundedRect::new(place.inset(0.5), BOX_RADIUS);
    painter.stroke(&edge, highlight, &StrokeStyle::new(1.0));
}

/// The color of the letters of the match that the person is at, whose ground
/// is the highlight.
pub(in crate::controls) fn ink_of_find(cx: &PaintCx<'_>) -> Color {
    // The highlight is light where the text on accents is dark.
    cx.color(if cx.scheme() == Scheme::Light { Token::Text } else { Token::OnAccent })
}
