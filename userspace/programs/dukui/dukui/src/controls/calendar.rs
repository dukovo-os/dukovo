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
//! `.tiles()` makes the month a page of its own, for a window that is about
//! what was done on which day: the month is a heading at the start, each
//! day is a tile, a marked day's tile is filled, and the chosen day has a
//! ring. The days after today and those outside the month are faint.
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

mod week;

pub use week::{Week, week};

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{BRAND_FAMILY, Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::look::{DIMMED, Shown, from_start, same_act, two_stops};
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

/// The sizes of a calendar's parts.
#[derive(Clone, Copy)]
struct Sizes {
    /// A day's cell.
    cell: Size,
    /// How tall the header with the month and its chevrons is.
    header: f64,
    /// How tall the row of weekday names is.
    weekdays: f64,
}

/// The sizes among a window's other controls.
const SMALL: Sizes = Sizes { cell: Size::new(30.0, 26.0), header: 30.0, weekdays: 22.0 };

/// The sizes as tiles.
const LARGE: Sizes = Sizes { cell: Size::new(47.0, 42.0), header: 40.0, weekdays: 26.0 };

/// How wide the area of a chevron is.
const CHEVRON: f64 = 30.0;

/// The room between two tiles, and how round their corners are.
const TILE_GAP: Size = Size::new(7.0, 8.0);
const TILE_CORNER: f64 = 5.0;

/// The sizes of a small calendar, which the calendar of a range of days has
/// too.
pub(crate) const CELL_WIDTH: f64 = SMALL.cell.width;
pub(crate) const CELL_HEIGHT: f64 = SMALL.cell.height;
pub(crate) const HEADER: f64 = SMALL.header;
pub(crate) const WEEKDAYS: f64 = SMALL.weekdays;

/// The colors of a filled tile, from its top to its bottom.
const FILLED_TILE: (&str, &str) = ("button.prominent.4", "button.prominent.3");

/// The size of the month's name over the tiles, where it has the room, and
/// the least that it is made smaller to.
const HEADING: f32 = 26.0;
const SMALLEST_HEADING: f32 = 13.0;

/// The least room at each side of the words in a cell.
const BESIDE_WORDS: f64 = 1.0;

/// How many days before a month's first, and after its last, its grid
/// can show: the rest of a week.
const AROUND_MONTH: i64 = 7;

/// A calendar, as `calendar(date, make)` makes it.
pub struct Calendar<C, G> {
    date: Date,
    command: G,
    marked: Vec<Date>,
    tiles: bool,
    send: Rc<dyn Fn(Date) -> G>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// Shows a month with `date` chosen. A press on another day sends the command `make` gives for it.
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
        tiles: false,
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

    /// Shows the days as large tiles, the marked ones filled, for a page
    /// that is about what was done on which day.
    #[must_use]
    pub fn tiles(mut self) -> Calendar<C, G> {
        self.tiles = true;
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
            tiles: self.tiles,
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
    tiles: bool,
    send: Rc<dyn Fn(Date) -> Act>,
}

impl CalendarKind {
    /// The sizes that its parts have where there is the room.
    fn sizes(&self) -> Sizes {
        if self.tiles { LARGE } else { SMALL }
    }

    fn is_marked(&self, day: Date) -> bool {
        self.marked.binary_search(&day).is_ok()
    }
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
            strong: Vec::new(),
            names: Vec::new(),
            title: None,
            sizes: self.sizes(),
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
    /// The same for filled tiles, in a heavier weight.
    strong: Vec<Arc<Laid>>,
    /// The seven weekday names from the first day.
    names: Vec<Arc<Laid>>,
    title: Option<Arc<Laid>>,
    /// The sizes of its parts, as the last layout found them.
    sizes: Sizes,
    /// The way the region reads, as the last layout found it, which the
    /// cells' places for the screen reader follow.
    direction: Direction,
}

impl CalendarWidget {
    fn month(&self) -> Month {
        Month::new(self.kind.date, self.first_day)
    }

    fn width(&self) -> f64 {
        self.sizes.cell.width * 7.0
    }

    /// How far the days begin under the widget's top.
    fn above_days(&self) -> f64 {
        self.sizes.header + self.sizes.weekdays
    }

    /// The place of cell `index`, from the widget's top left, with the
    /// columns running the way the text does.
    fn cell(&self, index: usize, direction: Direction) -> Rect {
        let size = self.sizes.cell;
        let (row, column) = (index / 7, index % 7);
        let along = column as f64 * size.width;
        let x = match direction {
            Direction::LeftToRight => along,
            Direction::RightToLeft => self.width() - along - size.width,
        };
        Rect::new(Point::new(x, self.above_days() + row as f64 * size.height), size)
    }

    /// The chevron areas of the header, the one that goes back first: at
    /// its two ends, or both at its end over tiles, where the month's name
    /// is at the start.
    fn chevrons(&self, direction: Direction) -> (Rect, Rect) {
        let side = Size::new(CHEVRON, self.sizes.header);
        let back = if self.kind.tiles { self.width() - 2.0 * side.width } else { 0.0 };
        let at = |along: f64| {
            let x = match direction {
                Direction::LeftToRight => along,
                Direction::RightToLeft => self.width() - along - side.width,
            };
            Rect::new(Point::new(x, 0.0), side)
        };
        (at(back), at(self.width() - side.width))
    }

    /// The place of cell `index` in the window.
    fn cell_in(&self, cx: &PaintCx<'_>, index: usize) -> Rect {
        placed(cx.bounds(), self.cell(index, cx.direction()))
    }

    /// The sizes in a room as wide as `width`: a narrow one, as a window has
    /// for large text, makes the cells narrower as far as their words let it.
    fn sizes_in(&self, width: f64) -> Sizes {
        let whole = self.kind.sizes();
        let number = widest(&self.numbers).max(widest(&self.strong));
        let gap = if self.kind.tiles { TILE_GAP.width } else { 0.0 };
        let least = room_for((number + gap).max(widest(&self.names))).min(whole.cell.width);
        let cell = (width / 7.0).floor().clamp(least, whole.cell.width);
        Sizes { cell: Size::new(cell, whole.cell.height), ..whole }
    }

    fn paint_header(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let at = |area: Rect| placed(bounds, area);
        let (back, ahead) = self.chevrons(direction);
        paint_chevron(cx, painter, at(back), direction == Direction::LeftToRight, Token::Text);
        paint_chevron(cx, painter, at(ahead), direction == Direction::RightToLeft, Token::Text);
        let Some(title) = &self.title else { return };
        let size = title.size();
        let left = if self.kind.tiles {
            from_start(bounds, direction, 0.0, size.width)
        } else {
            bounds.left() + ((self.width() - size.width) / 2.0).round()
        };
        let top = bounds.top() + ((self.sizes.header - size.height) / 2.0).round();
        title.paint(painter, Point::new(left, top), cx.color(Token::Text), Antialias::Gray);
    }

    fn paint_names(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let sizes = self.sizes;
        for (column, name) in self.names.iter().enumerate() {
            let mut place = self.cell_in(cx, column);
            place.origin.y = cx.bounds().top() + sizes.header;
            place.size.height = sizes.weekdays;
            name.paint(painter, centered(name, place), cx.color(Token::Muted), Antialias::Gray);
        }
    }

    /// Draws `day` among a window's other controls: a disc under the chosen
    /// day, a ring round today and a dot under a marked day.
    fn paint_day(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, day: Date, cell: Rect) {
        let chosen = day == self.kind.date;
        let look = DayLook {
            mark: chosen.then_some(DayMark::Chosen),
            today: day == self.kind.today,
            inside: self.is_of_month(day),
            reach: true,
            lit: false,
        };
        let number = self.numbers.get(usize::from(day.day()) - 1).map(|laid| &**laid);
        paint_day(cx, painter, cell, look, number, false);
        if self.kind.is_marked(day) {
            let dot = Point::new(cell.center().x, cell.bottom() - 4.0);
            let ink = if chosen { Token::OnAccent } else { Token::Accent };
            painter.fill(&Circle::new(dot, 1.5), cx.color(ink));
        }
    }

    /// Draws `day` as a tile: filled when it is marked, with a ring when it
    /// is chosen, and with a line when it is today: round it in the accent
    /// color, or under its number on the fill, whose edge the ring is at.
    fn paint_tile(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, day: Date, cell: Rect) {
        let gap = Vector::new((TILE_GAP.width / 2.0).round(), (TILE_GAP.height / 2.0).round());
        let size = Size::new(cell.width() - TILE_GAP.width, cell.height() - TILE_GAP.height);
        let place = Rect::new(cell.origin + gap, size);
        let (marked, today) = (self.kind.is_marked(day), day == self.kind.today);
        let inside = self.is_of_month(day);
        let on_fill = cx.color_named("button.prominent.text");
        if marked {
            let (top, bottom) = FILLED_TILE;
            let fill = two_stops(&place, cx.color_named(top), cx.color_named(bottom));
            painter.fill(&RoundedRect::new(place, TILE_CORNER), fill);
            if today {
                let (width, height) = (14.0, 2.0);
                let left = (place.center().x - width / 2.0).round();
                let bar = Point::new(left, place.bottom() - 7.0);
                painter.fill(&Rect::new(bar, Size::new(width, height)), on_fill);
            }
        } else if today || inside {
            let (line, width) = match today {
                true if cx.high_contrast() => (Token::Text, 2.0),
                true => (Token::Accent, 1.5),
                false => (Token::Border, 1.0),
            };
            let edge = RoundedRect::new(place.inset(width / 2.0), TILE_CORNER);
            painter.stroke(&edge, cx.color(line), &StrokeStyle::new(width));
        }
        if day == self.kind.date {
            let ring = RoundedRect::new(place.outset(2.0), TILE_CORNER + 2.0);
            painter.stroke(&ring, cx.color(Token::Highlight), &StrokeStyle::new(2.0));
        }
        let (numbers, ink) = if marked {
            (&self.strong, on_fill)
        } else if inside && day <= self.kind.today {
            (&self.numbers, cx.color(Token::Text))
        } else {
            (&self.numbers, cx.color(Token::Muted))
        };
        if let Some(number) = numbers.get(usize::from(day.day()) - 1) {
            number.paint(painter, centered(number, place), ink, Antialias::Gray);
        }
    }

    /// Whether `day` is in the month that shows.
    fn is_of_month(&self, day: Date) -> bool {
        day.first_of_month() == self.kind.date.first_of_month()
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
        let (back, ahead) = self.chevrons(direction);
        if back.contains(at) {
            self.go_to(cx, self.kind.date.plus_months(-1));
        } else if ahead.contains(at) {
            self.go_to(cx, self.kind.date.plus_months(1));
        } else {
            let month = self.month();
            if let Some(index) =
                (0..month.rows * 7).find(|&index| self.cell(index, direction).contains(at))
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
        let relayout = moved || first_day != self.first_day || kind.tiles != self.kind.tiles;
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
        let numbers = |style: &TextStyle| {
            let line = |day: u8| {
                let words = cx.env().text(&format::number(f64::from(day)));
                cx.line(&words, style, None)
            };
            (1..=31).map(line).collect()
        };
        self.numbers = numbers(&TextStyle::body());
        self.strong = if self.kind.tiles {
            numbers(&TextStyle::body().weight(Weight::Semibold))
        } else {
            Vec::new()
        };
        let names = |width: Width| -> Vec<Arc<Laid>> {
            let name = |offset| {
                let weekday = nth_weekday(self.first_day, offset);
                let words = cx.env().text(&format::weekday(weekday, width));
                cx.line(&words, &TextStyle::caption(), None)
            };
            (0..7).map(name).collect()
        };
        let short = names(Width::Short);
        // Over tiles the row of names is as quiet as it can be.
        let is_narrow = self.kind.tiles || room.max.width < 7.0 * room_for(widest(&short));
        self.names = if is_narrow { names(Width::Narrow) } else { short };
        self.sizes = self.sizes_in(room.max.width);
        let title = cx.env().text(&format::month_year(self.kind.date));
        let title = if self.kind.tiles {
            let heading = |size| TextStyle::display().font(BRAND_FAMILY).size(size);
            let whole = cx.line(&title, &heading(HEADING), None);
            let share = (self.width() - 2.0 * CHEVRON) / whole.size().width;
            if share < 1.0 {
                let smaller = (f64::from(HEADING) * share).floor() as f32;
                cx.line(&title, &heading(smaller.max(SMALLEST_HEADING)), None)
            } else {
                whole
            }
        } else {
            cx.line(&title, &TextStyle::body(), None)
        };
        self.title = Some(title);
        let days = self.month().rows as f64 * self.sizes.cell.height;
        room.fit(Size::new(self.width(), self.above_days() + days))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let dim = if self.shown.available { 1.0 } else { DIMMED };
        painter.opacity(dim, |painter| {
            self.paint_header(cx, painter);
            self.paint_names(cx, painter);
            let month = self.month();
            for index in 0..month.rows * 7 {
                let day = month.day(index);
                let cell = self.cell_in(cx, index);
                if self.kind.tiles {
                    self.paint_tile(cx, painter, day, cell);
                } else {
                    self.paint_day(cx, painter, day, cell);
                }
            }
            if cx.ringed() {
                let index = usize::try_from(month.start.days_until(self.kind.date)).unwrap_or(0);
                painter.stroke(
                    &RoundedRect::new(self.cell_in(cx, index).inset(-1.0), 5.0),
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
            let place = placed(cx.bounds(), self.cell(index, self.direction));
            node.add_part(day_key(day), place, cell);
        }
    }
}

/// How a day of a grid is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DayMark {
    /// The chosen day, or an end of the chosen range.
    Chosen,
    /// A day between the ends of a range.
    Between,
}

/// How a day's cell looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DayLook {
    pub(crate) mark: Option<DayMark>,
    pub(crate) today: bool,
    /// Whether the day is of the month its grid shows.
    pub(crate) inside: bool,
    /// Whether it may be chosen: one out of reach is dim.
    pub(crate) reach: bool,
    /// Whether the keyboard is on it, in a calendar whose own widget does
    /// not have the focus.
    pub(crate) lit: bool,
}

/// Draws the day of `cell` with `number` as `look` says: a disc for the
/// chosen day, or in a calendar of `boxes`, which shows ranges, a rounded
/// box whose days between the ends have a soft ground.
pub(crate) fn paint_day(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    cell: Rect,
    look: DayLook,
    number: Option<&Laid>,
    boxes: bool,
) {
    let radius = (CELL_HEIGHT / 2.0 - 1.0).floor();
    let disc = Circle::new(cell.center(), radius);
    let square = RoundedRect::new(cell.inset(1.0), cx.token_size("corner.field"));
    let chosen = look.mark == Some(DayMark::Chosen);
    match look.mark {
        Some(DayMark::Chosen) if boxes => painter.fill(&square, cx.color(Token::Accent)),
        Some(DayMark::Chosen) => painter.fill(&disc, cx.color(Token::Accent)),
        Some(DayMark::Between) if cx.high_contrast() => {
            painter.stroke(&square, cx.color(Token::Text), &StrokeStyle::new(1.0));
        }
        Some(DayMark::Between) => painter.fill(&square, cx.color_named("selection")),
        None => {}
    }
    if look.today && !chosen {
        let ink = if cx.high_contrast() { Token::Text } else { Token::Accent };
        painter.stroke(
            &Circle::new(cell.center(), radius - 0.75),
            cx.color(ink),
            &StrokeStyle::new(1.5),
        );
    }
    if look.lit {
        painter.stroke(
            &RoundedRect::new(cell, 5.0),
            cx.color(Token::Focus),
            &StrokeStyle::new(2.0),
        );
    }
    let ink = match (chosen, look.inside && look.reach) {
        (true, _) => Token::OnAccent,
        (false, true) => Token::Text,
        (false, false) => Token::Muted,
    };
    let Some(laid) = number else { return };
    // One pixel above the middle, for the dot of a marked day.
    let origin = centered(laid, cell) - Vector::new(0.0, 1.0);
    let dim = if look.reach || cx.high_contrast() { 1.0 } else { 0.55 };
    painter.opacity(dim, |painter| laid.paint(painter, origin, cx.color(ink), Antialias::Gray));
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

/// `area`, which is from the top left of a widget at `bounds`, in the window.
fn placed(bounds: Rect, area: Rect) -> Rect {
    Rect::new(bounds.origin + Vector::new(area.origin.x, area.origin.y), area.size)
}

/// How wide the widest of `lines` is.
fn widest(lines: &[Arc<Laid>]) -> f64 {
    lines.iter().map(|line| line.size().width).fold(0.0, f64::max)
}

/// How wide a cell with words as wide as `words` is at the least.
fn room_for(words: f64) -> f64 {
    (words + 2.0 * BESIDE_WORDS).ceil()
}

/// Where `words` begin that are in the middle of `area`, whole pixels from
/// its corner.
fn centered(words: &Laid, area: Rect) -> Point {
    let size = words.size();
    Point::new(
        area.left() + ((area.width() - size.width) / 2.0).round(),
        area.top() + ((area.height() - size.height) / 2.0).round(),
    )
}

/// A chevron in the middle of `area`, pointing at the start edge when
/// `toward_start`: the way back in a left-to-right region.
pub(crate) fn paint_chevron(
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
