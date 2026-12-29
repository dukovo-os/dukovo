// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The time line of a document's earlier versions: a mark for each, the
//! oldest at the start and the document as it is now at the end, over the
//! names of the days and months they are of.
//!
//! The marks stand evenly, with more room where a time with a name of its
//! own begins, since most versions are of the last hours: at their places in
//! time they would lie on one another there. The line is one stop of the
//! keyboard, whose arrows go from version to version.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Direction, Laid, TextStyle};
use dukui_tokens::Token;

use super::{VersionsCmd, message};
use crate::access::{self, Action, Role};
use crate::controls::look::from_start;
use crate::element::{Act, Element, ElementKind, Kind};
use crate::format;
use crate::render::Painter;
use crate::time::Date;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
};
use crate::{DateTime, Text};

/// How high the marks' part of the line is, and the gap to the names.
const HEIGHT: f64 = 36.0;
const NAMES_GAP: f64 = 4.0;

/// A mark, and the one of the version that shows.
const MARK: Size = Size::new(9.0, 14.0);
const CHOSEN: Size = Size::new(14.0, 24.0);
const CORNER: f64 = 3.0;

/// The ring around the mark of the version that shows.
const RING: f64 = 2.0;

/// The room at the end for the document as it is now.
const NOW: f64 = 64.0;

/// The least gap between two names.
const APART: f64 = 12.0;

/// The side of a mark in the legend.
const SIGN: f64 = 8.0;

/// The days before yesterday that are still of last week.
const WEEK: i64 = 7;

/// Who made a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    App,
    Computer,
}

impl Mark {
    fn color(self) -> Token {
        match self {
            Mark::App => Token::Accent,
            Mark::Computer => Token::Muted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Moment {
    pub(super) when: DateTime,
    pub(super) mark: Mark,
}

/// The line of `moments`, from the oldest, which it is `now` after. The one
/// at `at` is chosen, which `said` says in words.
pub(super) fn time_line(
    moments: Vec<Moment>,
    now: DateTime,
    at: usize,
    said: Option<Text>,
) -> Element<VersionsCmd> {
    let times = times(moments.iter().map(|moment| moment.when.date()), now.date());
    let marks = moments.into_iter().map(|moment| moment.mark).collect();
    let kind = LineKind { marks, times, at, said };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

/// The mark `mark` as the legend has it.
pub(super) fn sign(mark: Mark) -> Element<VersionsCmd> {
    Element::new(Kind::Widget(Rc::new(SignKind(mark))), Vec::new(), false)
}

/// A time with a name of its own.
#[derive(Clone, Debug, PartialEq)]
struct Time {
    name: Text,
    /// Its first mark.
    first: usize,
}

/// What the day `day` is of, as seen from `today`: a number that differs
/// from time to time, and the name.
fn time_of(day: Date, today: Date) -> (i32, Text) {
    let ago = day.days_until(today);
    if ago <= 0 {
        return (-1, message("today"));
    }
    if ago == 1 {
        return (-2, message("yesterday"));
    }
    if ago <= WEEK {
        return (-3, message("last-week"));
    }
    let month = day.year() * 12 + i32::from(day.month());
    let this_year = day.year() == today.year();
    (month, if this_year { format::month(day) } else { format::month_year(day) })
}

/// The times that `days`, from the oldest, are of.
fn times(days: impl Iterator<Item = Date>, today: Date) -> Vec<Time> {
    let mut found: Vec<Time> = Vec::new();
    let mut last = None;
    for (first, day) in days.enumerate() {
        let (time, name) = time_of(day, today);
        if last.replace(time) != Some(time) {
            found.push(Time { name, first });
        }
    }
    found
}

#[derive(Clone, PartialEq)]
struct LineKind {
    marks: Rc<[Mark]>,
    times: Vec<Time>,
    at: usize,
    said: Option<Text>,
}

impl LineKind {
    /// How wide the place of one mark is on a line of `width`.
    fn step(&self, width: f64) -> f64 {
        let places = self.marks.len() + self.times.len();
        (width - NOW).max(0.0) / places.max(1) as f64
    }

    /// The middle of the mark `index` from the start of the line.
    fn middle(&self, index: usize, width: f64) -> f64 {
        let before = self.times.iter().filter(|time| time.first <= index).count();
        (index + before) as f64 * self.step(width)
    }

    /// Where the name of the time `index` starts.
    fn start(&self, index: usize, width: f64) -> f64 {
        (self.times[index].first + index) as f64 * self.step(width)
    }

    /// The mark nearest to `along` from the start of the line.
    fn nearest(&self, along: f64, width: f64) -> Option<usize> {
        let far = |index: usize| (self.middle(index, width) - along).abs();
        (0..self.marks.len()).min_by(|one, other| far(*one).total_cmp(&far(*other)))
    }
}

impl ElementKind for LineKind {
    fn name(&self) -> &'static str {
        "time_line"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Line { kind: self.clone(), names: Vec::new(), now: None, held: false })
    }
}

struct Line {
    kind: LineKind,
    /// The names that have room, with where each starts.
    names: Vec<(f64, Arc<Laid>)>,
    now: Option<Arc<Laid>>,
    /// Whether the person holds the mark.
    held: bool,
}

impl Line {
    fn look(&self, cx: &mut EventCx<'_>, at: Option<usize>) {
        if let Some(at) = at.filter(|at| *at != self.kind.at && *at < self.kind.marks.len()) {
            cx.send(Act::own(VersionsCmd::Look(at)));
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let width = cx.size().width;
        let x = pointer.position().x;
        let along = if cx.direction() == Direction::RightToLeft { width - x } else { x };
        match pointer.phase() {
            PointerPhase::Down => {
                self.held = true;
                self.look(cx, self.kind.nearest(along, width));
            }
            PointerPhase::Move if self.held => self.look(cx, self.kind.nearest(along, width)),
            PointerPhase::Up | PointerPhase::Leave | PointerPhase::Cancel => self.held = false,
            _ => {}
        }
        Handled::Yes
    }

    fn key(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let Key::Named(named) = key.key() else { return Handled::No };
        let mirrored = cx.direction() == Direction::RightToLeft;
        let (older, newer) = (self.kind.at.checked_sub(1), Some(self.kind.at + 1));
        let at = match named {
            Named::Left if mirrored => newer,
            Named::Right if mirrored => older,
            Named::Left | Named::Down => older,
            Named::Right | Named::Up => newer,
            Named::Home => Some(0),
            Named::End => self.kind.marks.len().checked_sub(1),
            _ => return Handled::No,
        };
        self.look(cx, at);
        Handled::Yes
    }

    fn act(&self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let at = match action {
            Action::Increment => Some(self.kind.at + 1),
            Action::Decrement => self.kind.at.checked_sub(1),
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the value is one of the line's places, and any other finds no mark"
            )]
            Action::SetValue(at) => Some(at.max(0.0) as usize),
            _ => return Handled::No,
        };
        self.look(cx, at);
        Handled::Yes
    }

    /// Draws a mark of `size` with its middle `along` from the start.
    fn paint_mark(
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        (along, size): (f64, Size),
        color: Color,
        hollow: bool,
    ) -> Rect {
        let bounds = cx.bounds();
        let left = from_start(bounds, cx.direction(), along - size.width / 2.0, size.width).round();
        let top = bounds.top() + ((HEIGHT - size.height) / 2.0).round();
        let place = Rect::new(Point::new(left, top), size);
        let outline = RoundedRect::new(place, CORNER);
        if hollow {
            let inner = RoundedRect::new(place.inset(1.0), CORNER - 1.0);
            painter.stroke(&inner, color, &StrokeStyle::new(2.0));
        } else {
            painter.fill(&outline, color);
            let line = RoundedRect::new(place.inset(0.5), CORNER - 0.5);
            let edge = Color::rgb8(0, 0, 0).with_alpha(0.5);
            painter.stroke(&line, edge, &StrokeStyle::new(1.0));
        }
        place
    }
}

impl AnyWidget for Line {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<LineKind>() else { return };
        if *kind != self.kind {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = room.max.width;
        let style = TextStyle::caption();
        let now = cx.line(&cx.env().text(&message("now")), &style, None);
        let height = now.size().height;
        // The name of a later time goes before that of an earlier one, where
        // there is no room for both.
        let mut end = width - now.size().width - APART;
        self.names.clear();
        for index in (0..self.kind.times.len()).rev() {
            let name = cx.line(&cx.env().text(&self.kind.times[index].name), &style, None);
            let start = self.kind.start(index, width);
            if start + name.size().width <= end {
                end = start - APART;
                self.names.push((start, name));
            }
        }
        self.now = Some(now);
        room.fit(Size::new(width, HEIGHT + NAMES_GAP + height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let base = Rect::new(
            Point::new(bounds.left(), bounds.top() + HEIGHT - 1.0),
            Size::new(bounds.width(), 1.0),
        );
        painter.fill(&base, cx.color(Token::Control));
        // Without colors, the outline tells the computer's copies.
        let hollow = |mark: Mark| cx.high_contrast() && mark == Mark::Computer;
        let place = |index: usize| self.kind.middle(index, bounds.width());
        for (index, mark) in self.kind.marks.iter().enumerate() {
            if index != self.kind.at {
                let color = cx.color(mark.color());
                Line::paint_mark(cx, painter, (place(index), MARK), color, hollow(*mark));
            }
        }
        let last = bounds.width() - NOW / 2.0;
        Line::paint_mark(cx, painter, (last, MARK), cx.color(Token::Ok), false);
        if let Some(mark) = self.kind.marks.get(self.kind.at) {
            let (at, color) = ((place(self.kind.at), CHOSEN), cx.color(mark.color()));
            let chosen = Line::paint_mark(cx, painter, at, color, hollow(*mark));
            let ring = RoundedRect::new(chosen.inset(-RING / 2.0), CORNER + RING / 2.0);
            painter.stroke(&ring, cx.color(Token::Text), &StrokeStyle::new(RING));
        }
        let muted = cx.color(Token::Muted);
        let top = bounds.top() + HEIGHT + NAMES_GAP;
        let now = self.now.iter().map(|now| (bounds.width() - now.size().width, now));
        for (start, name) in self.names.iter().map(|(start, name)| (*start, name)).chain(now) {
            let left = from_start(bounds, cx.direction(), start, name.size().width);
            name.paint(painter, Point::new(left, top), muted, Antialias::Gray);
        }
    }

    fn focus(&self) -> Focus {
        if self.kind.marks.is_empty() { Focus::None } else { Focus::Stop }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => self.act(cx, action),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let last = self.kind.marks.len().saturating_sub(1);
        node.set_role(Role::Slider);
        node.set_name(message("line"));
        node.set_value(self.kind.at as f64, 0.0..=last as f64);
        if let Some(said) = &self.kind.said {
            node.set_value_text(said.clone());
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
            node.add_action(Action::SetValue(self.kind.at as f64));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SignKind(Mark);

impl ElementKind for SignKind {
    fn name(&self) -> &'static str {
        "time_line_sign"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Sign(self.0))
    }
}

struct Sign(Mark);

impl AnyWidget for Sign {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(SIGN, SIGN))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let color = cx.color(self.0.color());
        if cx.high_contrast() && self.0 == Mark::Computer {
            painter.stroke(&cx.bounds().inset(1.0), color, &StrokeStyle::new(2.0));
        } else {
            painter.fill(&cx.bounds(), color);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[cfg(test)]
mod tests {
    use super::{LineKind, Mark, times};
    use crate::time::Date;

    fn day(month: u8, day: u8) -> Date {
        Date::new(2026, month, day).expect("a day of the calendar")
    }

    fn line(days: &[Date]) -> LineKind {
        let marks = days.iter().map(|_| Mark::App).collect();
        let times = times(days.iter().copied(), day(12, 23));
        LineKind { marks, times, at: 0, said: None }
    }

    #[test]
    fn times_are_named_from_today_back_to_months() {
        let days = [day(10, 1), day(10, 30), day(12, 2), day(12, 18), day(12, 22), day(12, 23)];
        let line = line(&days);
        let firsts: Vec<usize> = line.times.iter().map(|time| time.first).collect();
        assert_eq!(firsts, [0, 2, 3, 4, 5]);
        let names: Vec<String> =
            line.times[2..].iter().map(|time| time.name.in_english()).collect();
        assert_eq!(names, ["Last week", "Yesterday", "Today"]);
    }

    #[test]
    fn each_mark_has_a_place_of_its_own_and_is_found_there() {
        let line = line(&[day(10, 1), day(10, 1), day(12, 23), day(12, 23)]);
        let width = 700.0;
        let places: Vec<f64> = (0..4).map(|index| line.middle(index, width)).collect();
        assert!(places.is_sorted_by(|one, next| one < next), "{places:?}");
        assert!(line.start(0, width) < places[0]);
        assert!(places[1] < line.start(1, width) && line.start(1, width) < places[2]);
        for (index, place) in places.iter().enumerate() {
            assert_eq!(line.nearest(*place, width), Some(index));
        }
    }
}
