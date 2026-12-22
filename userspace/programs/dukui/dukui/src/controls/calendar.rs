// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `calendar(date, make)`: a month grid with the day `date` chosen
//! (section 12, and section A.3's clock).
//!
//! The grid shows the month `date` is in, its weeks starting on the first
//! day the person's settings name, and the weekday names and the digits in
//! their language. A press on a day, or an arrow key, sends the command
//! `make` gives for that day (the same command with another date in its
//! value field, as a slider's is); the chevrons in the header go a month
//! back or ahead, Page Up and Page Down do the same, and Home and End go
//! to the week's ends. The arrow keys follow the text's direction. A
//! calendar whose command cannot run is dim, takes no focus and sends
//! nothing, and its node gives the reason.
//!
//! Today is read from `time::settings::today()` when the view is
//! described, so a view that builds a calendar is built again at midnight
//! and the mark moves by itself; the app passes no "today". `.marked(days)`
//! puts a dot under each day that has something on it; it keeps only the
//! days the grid can show, so a view that marks years of days costs no more
//! than one that marks a month. The days outside the month show muted and
//! can be pressed, which moves the calendar to them.
//!
//! The screen reader gets a grid whose value is the chosen day in full
//! ("Wednesday, December 9, 2026"), which it may move by a day with
//! Increment and Decrement, and a grid cell for each day the grid shows,
//! named by its date in full, the chosen one selected; the default action
//! on a cell chooses its day, as a press does. Today and a marked day say
//! so in their description. A cell is a part of the
//! widget (`access::Node::add_part`) keyed by its date, so the reader keeps
//! its place on a day while the month shows.
//!
//! When the grid is wrong on a day, compare `Month::new`'s tests with the
//! first weekday and the month's length.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{Shown, from_start, same_act};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format::{self, DateStyle, Width};
use crate::render::Painter;
use crate::time::settings::{self, time_settings};
use crate::time::{Date, Weekday};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerPhase, UpdateCx, value_command,
};
use crate::window_tree::env::Direction;

/// How wide a day's cell is.
const CELL_WIDTH: f64 = 30.0;

/// How tall a day's cell is.
const CELL_HEIGHT: f64 = 26.0;

/// How tall the header with the month and its chevrons is.
const HEADER: f64 = 30.0;

/// How tall the row of weekday names is.
const WEEKDAYS: f64 = 22.0;

/// How many days before a month's first, and after its last, its grid
/// can show: the rest of a week.
const AROUND_MONTH: i64 = 7;

/// A calendar, as `calendar(date, make)` makes it.
pub struct Calendar<C, G> {
    date: Date,
    command: G,
    marked: Vec<Date>,
    send: Rc<dyn Fn(Date) -> G>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// A month grid with `date` chosen, whose press on another day sends the
/// command `make` gives for it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn calendar<C, G>(date: Date, make: impl Fn(Date) -> G + 'static) -> Calendar<C, G>
where
    G: Commands + SetsValue<Date>,
{
    let command = value_command(date, &make);
    Calendar {
        date,
        command,
        marked: Vec::new(),
        send: Rc::new(make),
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C, G> Calendar<C, G> {
    /// Puts a dot under each of `days`, the days that have something on
    /// them. Only the days the month's grid can show are kept.
    #[must_use]
    pub fn marked(mut self, days: impl IntoIterator<Item = Date>) -> Calendar<C, G> {
        let first = self.date.first_of_month();
        let from = first.plus_days(-AROUND_MONTH);
        let to = first.plus_months(1).plus_days(AROUND_MONTH);
        self.marked = days.into_iter().filter(|day| (from..to).contains(day)).collect();
        self.marked.sort_unstable();
        self.marked.dedup();
        self
    }

    /// The marked days it keeps, in order.
    #[cfg(test)]
    pub(crate) fn marked_days(&self) -> &[Date] {
        &self.marked
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Date>> IntoElement<C> for Calendar<C, G> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let send = self.send;
        let kind = CalendarKind {
            date: self.date,
            today: settings::today(),
            shown: Act::new(Rc::new(self.command), route),
            marked: self.marked,
            send: Rc::new(move |day| Act::new(Rc::new(send(day)), route)),
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

#[derive(Clone)]
struct CalendarKind {
    date: Date,
    today: Date,
    /// The command made for the day that shows.
    shown: Act,
    marked: Vec<Date>,
    send: Rc<dyn Fn(Date) -> Act>,
}

impl ElementKind for CalendarKind {
    fn name(&self) -> &'static str {
        "calendar"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CalendarWidget {
            shown: Shown::of(cx.env, &self.shown),
            kind: self.clone(),
            first_day: time_settings().first_day(),
            numbers: Vec::new(),
            names: Vec::new(),
            title: None,
            direction: Direction::LeftToRight,
        })
    }
}

/// The weeks of a month: where its first day falls and how many rows it
/// takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Month {
    /// The first day of the grid: the start of the week the month begins.
    pub(crate) start: Date,
    /// How many weeks the grid has.
    pub(crate) rows: usize,
}

impl Month {
    pub(crate) fn new(day: Date, first_day: Weekday) -> Month {
        let first = day.first_of_month();
        let start = first.start_of_week(first_day);
        let before = start.days_until(first).max(0) as usize;
        let rows = (before + usize::from(day.days_in_month())).div_ceil(7);
        Month { start, rows }
    }

    /// The day in the grid's cell `index`, counted along the rows.
    pub(crate) fn day(&self, index: usize) -> Date {
        self.start.plus_days(index as i64)
    }
}

struct CalendarWidget {
    kind: CalendarKind,
    shown: Shown,
    first_day: Weekday,
    /// The digits of days 1 to 31.
    numbers: Vec<Arc<Laid>>,
    /// The seven weekday names from the first day.
    names: Vec<Arc<Laid>>,
    title: Option<Arc<Laid>>,
    /// The way the region reads, as the last layout found it, which the
    /// cells' places for the screen reader follow.
    direction: Direction,
}

impl CalendarWidget {
    fn month(&self) -> Month {
        Month::new(self.kind.date, self.first_day)
    }

    fn width() -> f64 {
        CELL_WIDTH * 7.0
    }

    /// The place of cell `index`, from the widget's top left, with the
    /// columns running the way the text does.
    fn cell(index: usize, direction: Direction) -> Rect {
        let (row, column) = (index / 7, index % 7);
        let along = column as f64 * CELL_WIDTH;
        let x = match direction {
            Direction::LeftToRight => along,
            Direction::RightToLeft => Self::width() - along - CELL_WIDTH,
        };
        Rect::new(
            Point::new(x, HEADER + WEEKDAYS + row as f64 * CELL_HEIGHT),
            Size::new(CELL_WIDTH, CELL_HEIGHT),
        )
    }

    /// The chevron areas of the header: the one at the start goes back.
    fn chevrons(direction: Direction) -> (Rect, Rect) {
        let side = Size::new(CELL_WIDTH, HEADER);
        let start = Rect::new(Point::new(0.0, 0.0), side);
        let end = Rect::new(Point::new(Self::width() - CELL_WIDTH, 0.0), side);
        match direction {
            Direction::LeftToRight => (start, end),
            Direction::RightToLeft => (end, start),
        }
    }

    fn go_to(&self, cx: &mut EventCx<'_>, day: Date) {
        if self.shown.available && day != self.kind.date {
            cx.send((self.kind.send)(day));
        }
    }

    fn key(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let Key::Named(named) = key.key() else { return Handled::No };
        let date = self.kind.date;
        let forward = match cx.direction() {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        let wanted = match *named {
            Named::Up => date.plus_days(-7),
            Named::Down => date.plus_days(7),
            Named::Right | Named::Left if *named == forward => date.plus_days(1),
            Named::Right | Named::Left => date.plus_days(-1),
            Named::PageUp => date.plus_months(-1),
            Named::PageDown => date.plus_months(1),
            Named::Home => date.start_of_week(self.first_day),
            Named::End => date.start_of_week(self.first_day).plus_days(6),
            _ => return Handled::No,
        };
        self.go_to(cx, wanted);
        Handled::Yes
    }

    fn press(&self, cx: &mut EventCx<'_>, at: Point) {
        let direction = cx.direction();
        let (back, ahead) = Self::chevrons(direction);
        if back.contains(at) {
            self.go_to(cx, self.kind.date.plus_months(-1));
        } else if ahead.contains(at) {
            self.go_to(cx, self.kind.date.plus_months(1));
        } else {
            let month = self.month();
            if let Some(index) =
                (0..month.rows * 7).find(|&index| Self::cell(index, direction).contains(at))
            {
                self.go_to(cx, month.day(index));
            }
        }
    }
}

impl AnyWidget for CalendarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<CalendarKind>() else { return };
        let moved = kind.date.first_of_month() != self.kind.date.first_of_month();
        let first_day = time_settings().first_day();
        let relayout = moved || first_day != self.first_day;
        let changed = kind.date != self.kind.date
            || kind.today != self.kind.today
            || kind.marked != self.kind.marked
            || first_day != self.first_day;
        let renamed = !same_act(&kind.shown, &self.kind.shown);
        let shown = Shown::of(cx.env, &kind.shown);
        let availability = shown.available != self.shown.available;
        let reason = shown.reason != self.shown.reason;
        self.shown = shown;
        self.kind = kind.clone();
        self.first_day = first_day;
        if relayout {
            cx.relayout();
        } else if changed || availability {
            cx.repaint();
        }
        if changed || renamed || availability || reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.direction = cx.inherited.direction;
        let style = TextStyle::body();
        self.numbers = (1..=31)
            .map(|day| {
                let words = cx.env().text(&format::number(f64::from(day)));
                cx.line(&words, &style, None)
            })
            .collect();
        self.names = (0..7)
            .map(|offset| {
                let weekday = nth_weekday(self.first_day, offset);
                let words = cx.env().text(&format::weekday(weekday, Width::Short));
                cx.line(&words, &TextStyle::caption(), None)
            })
            .collect();
        let title = cx.env().text(&format::month_year(self.kind.date));
        self.title = Some(cx.line(&title, &TextStyle::body(), None));
        let rows = self.month().rows as f64;
        room.fit(Size::new(Self::width(), HEADER + WEEKDAYS + rows * CELL_HEIGHT))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let dim = if self.shown.available || cx.high_contrast() { 1.0 } else { 0.55 };
        // High contrast dims nothing, so there the ink says it.
        let muted = cx.high_contrast() && !self.shown.available;
        let text = if muted { Token::Muted } else { Token::Text };
        painter.opacity(dim, |painter| {
            let bounds = cx.bounds();
            let direction = cx.direction();
            let at = |rect: Rect| {
                Rect::new(bounds.origin + Vector::new(rect.origin.x, rect.origin.y), rect.size)
            };
            let (back, ahead) = Self::chevrons(direction);
            paint_chevron(cx, painter, at(back), direction == Direction::LeftToRight, text);
            paint_chevron(cx, painter, at(ahead), direction == Direction::RightToLeft, text);
            if let Some(title) = &self.title {
                let size = title.size();
                let origin = Point::new(
                    bounds.left() + ((Self::width() - size.width) / 2.0).round(),
                    bounds.top() + ((HEADER - size.height) / 2.0).round(),
                );
                title.paint(painter, origin, cx.color(text), Antialias::Gray);
            }
            for (column, name) in self.names.iter().enumerate() {
                let cell = at(Rect::new(Point::new(0.0, HEADER), Size::new(CELL_WIDTH, WEEKDAYS)));
                let left = from_start(bounds, direction, column as f64 * CELL_WIDTH, CELL_WIDTH);
                let size = name.size();
                let origin = Point::new(
                    left + ((CELL_WIDTH - size.width) / 2.0).round(),
                    cell.top() + ((WEEKDAYS - size.height) / 2.0).round(),
                );
                name.paint(painter, origin, cx.color(Token::Muted), Antialias::Gray);
            }
            let month = self.month();
            let this_month = self.kind.date.first_of_month();
            for index in 0..month.rows * 7 {
                let day = month.day(index);
                let cell = at(Self::cell(index, direction));
                let chosen = day == self.kind.date;
                let inside = day.first_of_month() == this_month;
                let disc = Circle::new(cell.center(), (CELL_HEIGHT / 2.0 - 1.0).floor());
                if chosen {
                    painter.fill(&disc, cx.color(Token::Accent));
                }
                if day == self.kind.today && !chosen {
                    let ink = if cx.high_contrast() { Token::Text } else { Token::Accent };
                    painter.stroke(
                        &Circle::new(cell.center(), (CELL_HEIGHT / 2.0 - 1.0).floor() - 0.75),
                        cx.color(ink),
                        &StrokeStyle::new(1.5),
                    );
                }
                let ink = match (chosen, inside) {
                    (true, _) => Token::OnAccent,
                    (false, true) => text,
                    (false, false) => Token::Muted,
                };
                if let Some(laid) = self.numbers.get(usize::from(day.day()) - 1) {
                    let size = laid.size();
                    let origin = Point::new(
                        cell.left() + ((CELL_WIDTH - size.width) / 2.0).round(),
                        cell.top() + ((CELL_HEIGHT - size.height) / 2.0).round() - 1.0,
                    );
                    laid.paint(painter, origin, cx.color(ink), Antialias::Gray);
                }
                if self.kind.marked.binary_search(&day).is_ok() {
                    let dot = Point::new(cell.center().x, cell.bottom() - 4.0);
                    let ink = if chosen { Token::OnAccent } else { Token::Accent };
                    painter.fill(&Circle::new(dot, 1.5), cx.color(ink));
                }
            }
            if cx.ringed() {
                let index = usize::try_from(month.start.days_until(self.kind.date)).unwrap_or(0);
                let cell = at(Self::cell(index, direction));
                painter.stroke(
                    &RoundedRect::new(cell.inset(-1.0), 5.0),
                    cx.color(Token::Focus),
                    &StrokeStyle::new(2.0),
                );
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => {
                let primary =
                    pointer.button().is_none_or(|button| button == PointerButton::Primary);
                if pointer.phase() == PointerPhase::Down && primary {
                    self.press(cx, pointer.position());
                    return Handled::Yes;
                }
                Handled::No
            }
            Event::Key(key) => self.key(cx, key),
            Event::Action(Action::Default) => {
                let month = self.month();
                let Some(day) = cx.part().and_then(|key| {
                    (0..month.rows * 7)
                        .map(|index| month.day(index))
                        .find(|day| day_key(*day) == key)
                }) else {
                    return Handled::No;
                };
                self.go_to(cx, day);
                Handled::Yes
            }
            Event::Action(Action::Increment) => {
                self.go_to(cx, self.kind.date.plus_days(1));
                Handled::Yes
            }
            Event::Action(Action::Decrement) => {
                self.go_to(cx, self.kind.date.plus_days(-1));
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Grid);
        node.set_name(format::month_year(self.kind.date));
        node.set_value_text(format::date(self.kind.date, DateStyle::Full));
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            }
        }
        let origin = cx.bounds().origin;
        let month = self.month();
        for index in 0..month.rows * 7 {
            let day = month.day(index);
            let mut cell = access::Node::default();
            cell.set_role(Role::GridCell);
            cell.set_name(format::date(day, DateStyle::Full));
            cell.set_position(index % 7 + 1, 7);
            if day == self.kind.date {
                cell.set_state(State::Selected);
            }
            if day == self.kind.today {
                cell.add_to_description([Text::message("dukui-calendar-today")]);
            }
            if self.kind.marked.binary_search(&day).is_ok() {
                cell.add_to_description([Text::message("dukui-calendar-marked")]);
            }
            if self.shown.available {
                cell.add_action(Action::Default);
            }
            let place = Self::cell(index, self.direction);
            let place = Rect::new(origin + Vector::new(place.origin.x, place.origin.y), place.size);
            node.add_part(day_key(day), place, cell);
        }
    }
}

/// The key of `day`'s cell among a calendar's parts: its date, which no
/// other cell of a grid has.
fn day_key(day: Date) -> u64 {
    // A year of the calendar's range fits 23 bits, a month 4 and a day 5.
    let year = u64::from(day.year().unsigned_abs());
    let before = u64::from(day.year() < 0);
    (before << 40) | (year << 9) | (u64::from(day.month()) << 5) | u64::from(day.day())
}

/// The weekday `offset` days after `first`.
pub(crate) fn nth_weekday(first: Weekday, offset: usize) -> Weekday {
    const WEEK: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
    WEEK[(usize::from(first.days_from_monday()) + offset) % 7]
}

/// A chevron in the middle of `area`, pointing at the start edge when
/// `toward_start`: the way back in a left-to-right region.
fn paint_chevron(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    area: Rect,
    toward_start: bool,
    ink: Token,
) {
    let center = area.center();
    let (tip, tail) = if toward_start { (-3.0, 3.0) } else { (3.0, -3.0) };
    let mut path = Path::new();
    path.move_to(Point::new(center.x + tail, center.y - 5.0));
    path.line_to(Point::new(center.x + tip, center.y));
    path.line_to(Point::new(center.x + tail, center.y + 5.0));
    painter.stroke(&path, cx.color(ink), &StrokeStyle::new(1.5));
}
