// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lanes: a row for each part of the app and of the system, over the
//! same stretch of time.
//!
//! They are one stop of Tab's. Up and Down go from lane to lane, Left and
//! Right from thing to thing in one, as they go in time, which runs from
//! left to right in every language. The names are at the side where lines
//! begin.
//!
//! The wheel makes the stretch shorter or longer over the bars, and moves
//! the lanes, where there are more than fit, over their names.

use std::ops::Range;
use std::sync::Arc;

use dukui::access::{Action, Node, Role, State};
use dukui::prelude::*;
use dukui::widget::{
    AccessCx, BuildCx, Direction, Event, EventCx, Handled, KeyCode, KeyEvent, KeyPhase, LayoutCx,
    PaintCx, PointerButton, ScrollDelta, TextLayout, UpdateCx, Widget,
};
use trace_model::chosen::Chosen;
use trace_model::lanes::What;
use trace_model::{Thing, Time};

use super::command::TraceCommand;
use super::paint::{self, AMBER, Bars, Laying, color_in_lane, fitted, moved, ring};
use super::words;
use crate::look::{Rows, Step};

/// How high a lane is.
pub const LANE: f64 = 39.0;
/// Where its bars are in it, and how high they are.
const BAR_TOP: f64 = 6.0;
const BAR: f64 = 20.0;
/// How wide the names are, and how wide where there is little room.
pub const NAMES: f64 = 150.0;
const NAMES_NARROW: f64 = 96.0;
/// Below this width the names are narrow.
const NARROW: f64 = 520.0;
/// The room before a name.
const BEFORE_NAME: f64 = 12.0;
/// And after it.
const AFTER_NAME: f64 = 4.0;
/// How far a press moves before it chooses a stretch.
const DRAGS_FROM: f64 = 4.0;
/// How far beside a bar a press is still on it.
const NEAR: f64 = 3.0;
/// How far the wheel turns until the stretch is twice as long: a bit more
/// than two notches.
const TWICE: f64 = 120.0;
/// How far Page Up and Page Down go, in stretches.
const PAGE: f64 = 0.5;
/// How strong the ground of a chosen stretch is.
const CHOSEN: f32 = 0.10;

/// A lane as it is shown.
#[derive(Clone, PartialEq)]
pub struct Shown {
    /// What it shows.
    pub what: What,
    /// Its name.
    pub name: Text,
    /// What more is said of it.
    pub more: Text,
    /// How much is in it.
    pub count: usize,
}

/// The element of the lanes.
pub struct Lanes {
    /// What they show.
    pub rows: Rows,
    /// The numbers of the late frames.
    pub late: Arc<[u32]>,
    /// The lanes, from the top.
    pub shown: Vec<Shown>,
    /// The stretch that shows.
    pub time: Time,
    /// The one that is chosen.
    pub chosen: Option<Chosen>,
    /// Where the keyboard is.
    pub at: Option<Thing>,
    pub lane: Option<What>,
    /// What the panel is about.
    pub thing: Option<Thing>,
}

impl Lanes {
    /// The element.
    pub fn into_element(self) -> Element<TraceCommand> {
        LanesWidget::element(self)
    }
}

/// How wide the names are in lanes that are `width` wide.
pub fn names_of(width: f64) -> f64 {
    if width < NARROW { NAMES_NARROW } else { NAMES }
}

/// Where the bars are, from the left end of lanes `width` wide, and how wide
/// they are.
pub fn bars_of(width: f64, direction: Direction) -> (f64, f64) {
    let names = names_of(width);
    let left = if direction == Direction::RightToLeft { 0.0 } else { names };
    (left, (width - names).max(1.0))
}

/// What a turn of the wheel over the bars does: up shows a shorter stretch
/// around the pointer, which is at `place` of it, and to the side goes on in
/// time. `width` is that of the bars.
pub fn turned(scroll: &ScrollDelta, place: f64, width: f64) -> TraceCommand {
    let by = scroll.delta();
    if by.x.abs() > by.y.abs() {
        TraceCommand::Pan(by.x / width)
    } else {
        TraceCommand::Zoom((by.y / TWICE).exp2(), place)
    }
}

/// The words of a lane, and its bars, as they were laid out.
struct Laid {
    /// Its name, and what more is said of it, as far as there is room.
    names: [Option<TextLayout>; 2],
    bars: Bars,
    /// The names of the commands, beside their bars.
    beside: Vec<(TextLayout, Point)>,
}

/// What the pointer is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// It went down at `from` in the lane of this number, and is at `to`.
    Chooses { lane: usize, from: f64, to: f64 },
    /// It takes the time with it, and was last at this place.
    Moves(f64),
}

/// The lanes between two views.
struct LanesWidget {
    of: Lanes,
    laid: Vec<Laid>,
    width: f64,
    press: Option<Press>,
    is_focused: bool,
}

impl LanesWidget {
    fn new(of: &Lanes) -> LanesWidget {
        let of = Lanes {
            rows: of.rows.clone(),
            late: Arc::clone(&of.late),
            shown: of.shown.clone(),
            time: of.time.clone(),
            chosen: of.chosen.clone(),
            ..*of
        };
        LanesWidget { of, laid: Vec::new(), width: 0.0, press: None, is_focused: false }
    }

    /// The moment at `x`, from the left end of the bars, which are `width`
    /// wide.
    fn moment(&self, x: f64, width: f64) -> u64 {
        let length = (self.of.time.end - self.of.time.start) as f64;
        self.of.time.start + ((x / width).clamp(0.0, 1.0) * length) as u64
    }

    /// The number of the lane at `y`.
    fn lane_at(&self, y: f64) -> Option<usize> {
        let at = (y / LANE).floor();
        (at >= 0.0 && (at as usize) < self.of.shown.len()).then_some(at as usize)
    }

    /// What is at `x` in the lane `lane`, or right beside that.
    fn thing_at(&self, lane: usize, x: f64, width: f64) -> Option<Thing> {
        let row = self.of.rows.of_lane(self.of.shown.get(lane)?.what)?;
        let find = |near: f64| {
            let time = self.moment(x - near, width)..self.moment(x + near, width);
            row.top(self.of.rows.trace(), &time)
        };
        find(0.5).or_else(|| find(NEAR))
    }

    /// Picks what is at `x` in the lane `lane`.
    fn pick(&self, cx: &mut EventCx<'_, TraceCommand>, lane: usize, x: f64, width: f64) {
        if let Some(shown) = self.of.shown.get(lane) {
            cx.send(TraceCommand::Pick(self.thing_at(lane, x, width), shown.what));
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, TraceCommand>, pointer: &PointerEvent) -> Handled {
        let (left, width) = bars_of(self.width, cx.direction());
        let at = pointer.position();
        let x = at.x - left;
        let is_on_name = !(0.0..width).contains(&x);
        match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(button)) => {
                let Some(lane) = self.lane_at(at.y) else { return Handled::No };
                let what = self.of.shown[lane].what;
                match button {
                    PointerButton::Primary if is_on_name => cx.send(TraceCommand::Enter(what)),
                    PointerButton::Primary => {
                        self.press = Some(Press::Chooses { lane, from: x, to: x });
                    }
                    PointerButton::Middle if !is_on_name => self.press = Some(Press::Moves(x)),
                    PointerButton::Secondary => {
                        // The menu is that of what is under the pointer.
                        if is_on_name {
                            cx.send(TraceCommand::Enter(what));
                        } else {
                            self.pick(cx, lane, x, width);
                        }
                        return Handled::No;
                    }
                    _ => return Handled::No,
                }
            }
            (PointerPhase::Move, _) => match &mut self.press {
                Some(Press::Chooses { to, .. }) => {
                    *to = x.clamp(0.0, width);
                    cx.repaint();
                }
                Some(Press::Moves(last)) => {
                    let by = *last - x;
                    *last = x;
                    cx.send(TraceCommand::Pan(by / width));
                }
                None => return Handled::No,
            },
            (PointerPhase::Up, _) => {
                let Some(press) = self.press.take() else { return Handled::No };
                cx.repaint();
                match press {
                    Press::Chooses { from, to, .. } if (to - from).abs() > DRAGS_FROM => {
                        let [start, end] = [from.min(to), from.max(to)];
                        let time = self.moment(start, width)..self.moment(end, width);
                        cx.send(TraceCommand::Choose(time));
                    }
                    Press::Chooses { lane, from, .. } => self.pick(cx, lane, from, width),
                    Press::Moves(_) => {}
                }
            }
            (PointerPhase::Cancel, _) => {
                self.press = None;
                cx.repaint();
                return Handled::No;
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn key(&mut self, cx: &mut EventCx<'_, TraceCommand>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        if key.phase() == KeyPhase::Up || held.control || held.alt || held.logo || held.shift {
            return Handled::No;
        }
        let command = match key.code() {
            KeyCode::ArrowRight => TraceCommand::Go(Step::Next),
            KeyCode::ArrowLeft => TraceCommand::Go(Step::Back),
            KeyCode::Home => TraceCommand::Go(Step::First),
            KeyCode::End => TraceCommand::Go(Step::Last),
            KeyCode::PageDown => TraceCommand::Pan(PAGE),
            KeyCode::PageUp => TraceCommand::Pan(-PAGE),
            KeyCode::Enter => TraceCommand::CloseIn,
            KeyCode::Escape if self.press.take().is_some() => {
                cx.repaint();
                return Handled::Yes;
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown => {
                let shown = &self.of.shown;
                let at = shown.iter().position(|lane| Some(lane.what) == self.of.lane);
                let to = match at {
                    None => Some(0),
                    Some(at) if key.code() == KeyCode::ArrowUp => at.checked_sub(1),
                    Some(at) => Some(at + 1),
                };
                match to.and_then(|to| shown.get(to)) {
                    Some(lane) => TraceCommand::Enter(lane.what),
                    None => return Handled::Yes,
                }
            }
            _ => return Handled::No,
        };
        cx.send(command);
        Handled::Yes
    }

    /// Draws the chosen stretch over `bars`, the place of all bars: over the
    /// lane of the frames for a frame, else over all lanes.
    fn paint_chosen(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bars: Rect) {
        let Some(chosen) = &self.of.chosen else { return };
        let laying = self.laying(bars);
        let time = chosen.time(self.of.rows.trace());
        if time.end <= self.of.time.start || time.start >= self.of.time.end {
            return;
        }
        let mut place = bars;
        if matches!(chosen, Chosen::Frame(_)) {
            let frames = self.of.shown.iter().position(|lane| lane.what == What::Frames);
            let Some(lane) = frames else { return };
            place.origin.y += lane as f64 * LANE;
            place.size.height = LANE;
        }
        // Beside the bar, whose own line stays in sight.
        let (left, right) = (laying.x(time.start) - 1.0, laying.x(time.end) + 1.0);
        paint_stretch(cx, painter, place, left..right);
    }

    fn laying(&self, place: Rect) -> Laying<'_> {
        Laying { trace: self.of.rows.trace(), time: &self.of.time, place, cuts: false }
    }

    /// Draws the late frames over the others, in `bars`, the place of the
    /// bars of their lane: where many frames are one bar, a late one among
    /// them is seen.
    fn paint_late(&self, painter: &mut Painter<'_>, bars: Rect) {
        const NARROWEST: f64 = 2.0;
        let trace = self.of.rows.trace();
        let laying = self.laying(bars);
        let time = &self.of.time;
        let start = |at: u32| trace.frames[at as usize].start_ns;
        let late = &self.of.late;
        let each_point = (time.end - time.start) as f64 / bars.width();
        let mut next = late.partition_point(|&at| start(at) < time.start);
        while let Some(&at) = late.get(next).filter(|&&at| start(at) < time.end) {
            let of = trace.time(Thing::Frame(at));
            let left = laying.x(of.start);
            // Wider ones are drawn with the rest.
            if laying.x(of.end) - left <= NARROWEST {
                let place = Rect::new(
                    Point::new(left.min(bars.right() - NARROWEST), bars.top()),
                    Size::new(NARROWEST, bars.height()),
                );
                painter.fill(&place, AMBER);
            }
            let after = of.start + (each_point * NARROWEST) as u64;
            next += 1;
            next += late[next..].partition_point(|&at| start(at) < after);
        }
    }

    fn paint_lane(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, number: usize, row: Rect) {
        let (left, width) = bars_of(self.width, cx.direction());
        let is_mirrored = cx.direction() == Direction::RightToLeft;
        let names = names_of(self.width);
        let Laid { names: [name, more], bars, beside } = &self.laid[number];
        let shown = &self.of.shown[number];

        let name_left = if is_mirrored { row.right() - names } else { row.left() };
        let cell = Rect::new(Point::new(name_left, row.top()), Size::new(names, row.height()));
        painter.fill(&cell, cx.color(Token::Pane));
        let is_here = self.of.lane == Some(shown.what) && self.is_focused;
        let ink = if is_here { Token::Instruction } else { Token::Text };
        let lines = [(name, ink), (more, Token::Muted)];
        let lines = lines.into_iter().filter_map(|(words, ink)| Some((words.as_ref()?, ink)));
        let height: f64 = lines.clone().map(|(words, _)| words.height()).sum();
        let mut top = row.top() + (row.height() - height) / 2.0;
        for (words, ink) in lines {
            let x = if is_mirrored {
                cell.right() - BEFORE_NAME - words.width()
            } else {
                cell.left() + BEFORE_NAME
            };
            cx.draw_text(painter, words, Point::new(x, top), cx.color(ink));
            top += words.height();
        }
        if is_here {
            let x = if is_mirrored { cell.right() - 3.0 } else { cell.left() };
            let mark = Rect::new(Point::new(x, cell.top()), Size::new(3.0, cell.height()));
            painter.fill(&mark, cx.color(Token::Accent));
        }

        let place = Rect::new(Point::new(row.left() + left, row.top()), Size::new(width, LANE));
        painter.clip(&place, |painter| {
            bars.paint(cx, painter, row.origin);
            if shown.what == What::Frames {
                let bars = Point::new(place.left(), place.top() + BAR_TOP);
                self.paint_late(painter, Rect::new(bars, Size::new(width, BAR)));
            }
            for (words, at) in beside {
                let at = Point::new(at.x + row.left(), at.y + row.top());
                cx.draw_text(painter, words, at, cx.color(Token::Text));
            }
            for thing in [self.of.thing, self.of.at].into_iter().flatten() {
                if let Some(bar) = bars.place_of(thing) {
                    ring(cx, painter, moved(bar, row.origin));
                }
            }
        });
        let line = cx.color(Token::Border);
        let edge = if is_mirrored { cell.left() } else { cell.right() - 1.0 };
        painter.fill(&Rect::new(Point::new(edge, row.top()), Size::new(1.0, LANE)), line);
        let below = Point::new(row.left(), row.bottom() - 1.0);
        painter.fill(&Rect::new(below, Size::new(row.width(), 1.0)), line);
    }
}

/// The names of the commands beside `bars`, each as far as there is room
/// before the next bar.
fn beside(
    cx: &LayoutCx<'_>,
    bars: &Bars,
    right: f64,
    name: impl Fn(Thing) -> Option<Text>,
) -> Vec<(TextLayout, Point)> {
    /// Between a bar and its name.
    const GAP: f64 = 4.0;
    /// In less room than this a name says nothing.
    const LEAST: f64 = 14.0;
    let named = bars.gaps().filter_map(|(thing, bar, next)| {
        let left = bar.right() + GAP;
        let room = next.unwrap_or(right) - GAP - left;
        let words = name(thing?).filter(|_| room >= LEAST)?;
        let style = TextStyle::body().size(11.5);
        let words = fitted(cx, &words, &style, room)?;
        let top = bar.top() + (bar.height() - words.height()) / 2.0;
        Some((words, Point::new(left, top)))
    });
    named.collect()
}

impl Widget<TraceCommand> for LanesWidget {
    type Element = Lanes;

    fn build(of: &Lanes, _cx: &mut BuildCx<'_>) -> Self {
        LanesWidget::new(of)
    }

    fn update(&mut self, of: &Lanes, cx: &mut UpdateCx<'_>) {
        let was = &self.of;
        if !was.rows.is_same(&of.rows) || was.time != of.time || was.shown != of.shown {
            cx.relayout();
        } else if (&was.chosen, was.at, was.lane, was.thing)
            != (&of.chosen, of.at, of.lane, of.thing)
        {
            cx.repaint();
            cx.accessibility_changed();
        }
        let new = LanesWidget::new(of);
        self.of = new.of;
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.width = room.max.width;
        let (left, width) = bars_of(self.width, cx.direction());
        let names = names_of(self.width);
        let trace = self.of.rows.trace();
        let place = Rect::new(Point::new(left, BAR_TOP), Size::new(width, BAR));
        let laying = Laying { trace, time: &self.of.time, place, cuts: false };
        let lay = |shown: &Shown| {
            let words = |thing| words::in_lane(trace, shown.what, thing);
            let is_named_beside = shown.what == What::Commands;
            let mut bars = Bars::default();
            if let Some(row) = self.of.rows.of_lane(shown.what) {
                let color = |thing| color_in_lane(trace, shown.what, thing);
                let inside = |thing| words(thing).filter(|_| !is_named_beside);
                bars.add(cx, &laying, row, color, inside);
            }
            let beside =
                if is_named_beside { beside(cx, &bars, place.right(), words) } else { Vec::new() };
            let named = |words, style| fitted(cx, words, &style, names - BEFORE_NAME - AFTER_NAME);
            let name = TextStyle::body().size(12.5);
            Laid {
                names: [named(&shown.name, name), named(&shown.more, paint::small())],
                bars,
                beside,
            }
        };
        self.laid = self.of.shown.iter().map(lay).collect();
        Size::new(self.width, self.of.shown.len() as f64 * LANE)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let row = |number: usize| {
            let top = bounds.top() + number as f64 * LANE;
            Rect::new(Point::new(bounds.left(), top), Size::new(bounds.width(), LANE))
        };
        let seen = painter.visible();
        for number in 0..self.laid.len() {
            if row(number).intersect(&seen).is_some() {
                self.paint_lane(cx, painter, number, row(number));
            }
        }
        let (left, width) = bars_of(self.width, cx.direction());
        let corner = Point::new(bounds.left() + left, bounds.top());
        let bars = Rect::new(corner, Size::new(width, bounds.height()));
        self.paint_chosen(cx, painter, bars);
        if let Some(Press::Chooses { from, to, .. }) = self.press
            && (to - from).abs() > DRAGS_FROM
        {
            let [start, end] = [from.min(to), from.max(to)].map(|x| bars.left() + x);
            paint_stretch(cx, painter, bars, start..end);
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, TraceCommand>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Scroll(scroll) => {
                let (left, width) = bars_of(self.width, cx.direction());
                let x = scroll.position().x - left;
                if !(0.0..width).contains(&x) {
                    return Handled::No;
                }
                cx.send(turned(scroll, x / width, width));
                Handled::Yes
            }
            Event::Key(key) => self.key(cx, key),
            Event::Focus(is_focused) => {
                self.is_focused = *is_focused;
                cx.repaint();
                Handled::Yes
            }
            Event::Action(Action::Default) => {
                let lane = cx.part().and_then(|part| self.of.shown.get(part as usize));
                let Some(lane) = lane else { return Handled::No };
                cx.send(TraceCommand::Enter(lane.what));
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Group);
        node.set_name(t!("lanes-name"));
        if let Some(at) = self.of.at {
            node.set_value_text(words::in_full(self.of.rows.trace(), at));
        }
        node.add_action(Action::Focus);
        let bounds = cx.bounds();
        for (number, shown) in self.of.shown.iter().enumerate() {
            let mut lane = Node::default();
            lane.set_role(Role::ListItem);
            lane.set_name(shown.in_full());
            if self.of.lane == Some(shown.what) {
                lane.set_state(State::Selected);
            }
            lane.add_action(Action::Default);
            let top = bounds.top() + number as f64 * LANE;
            let place = Rect::new(Point::new(bounds.left(), top), Size::new(bounds.width(), LANE));
            node.add_part(number as u64, place, lane);
        }
    }
}

impl Shown {
    /// What the screen reader says of the lane.
    pub fn in_full(&self) -> Text {
        let (name, more) = (self.name.clone(), self.more.clone());
        t!("lane-in-full", name = name, more = more, count = self.count)
    }
}

/// Paints what is chosen over `place`, from `across.start` to `across.end`.
fn paint_stretch(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect, across: Range<f64>) {
    let ink = cx.color(Token::Text);
    let height = place.height();
    let at = |x: f64, width: f64| {
        Rect::new(Point::new(x, place.top()), Size::new(width, height)).intersect(&place)
    };
    if let Some(ground) = at(across.start, across.end - across.start) {
        painter.fill(&ground, ink.with_alpha(CHOSEN));
    }
    for line in [at(across.start - 1.0, 1.0), at(across.end, 1.0)].into_iter().flatten() {
        painter.fill(&line, ink);
    }
}
