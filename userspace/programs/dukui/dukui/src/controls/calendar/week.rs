// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `week(day)`: the days of one week in a row of small tiles, to look at:
//! what was done on which of them. A calendar is what a day is chosen in.
//!
//! The week starts on the first day the person's settings name. A marked
//! day's tile is filled, and today has a ring. Today is read as the view is
//! described, as for a calendar, so the ring moves at midnight, and when the
//! person sets the clock, with nothing for the app to do.
//!
//! The screen reader finds a cell for each day, named by its date, which
//! says of itself what a calendar's does. The words beside a week say how
//! many of its days are marked: [`system::week_of`](crate::system::week_of)
//! gives them.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::{centered, day_key, placed};
use crate::access::{self, Role};
use crate::controls::look::clearer_on;
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format::{self, DateStyle, Width};
use crate::render::Painter;
use crate::text::Text;
use crate::time::Date;
use crate::time::settings::{today, week_of};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;

/// A tile's side, the gap to the next, and how round its corners are.
const TILE: f64 = 25.0;
const GAP: f64 = 5.0;
const CORNER: f64 = 5.0;

/// How far the ring of today is from its tile, how wide it is, and the room
/// above and below the tiles for it.
const RING_FROM: f64 = 2.0;
const RING: f64 = 2.0;
const ROOM: f64 = RING_FROM + RING / 2.0;

/// How large the letter of a day is.
const LETTER: f32 = 11.5;

/// A week, as [`week`] makes it.
#[derive(Clone, Debug)]
pub struct Week {
    days: Vec<Date>,
    marked: Vec<Date>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// The week that `day` is in, to look at.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(played: Vec<Date>) -> Element<()> {
/// week(system::today()).marked(played).into_element()
/// # }
/// ```
#[must_use]
#[track_caller]
pub fn week(day: Date) -> Week {
    Week { days: week_of(day).collect(), marked: Vec::new(), made: MadeAt::here() }
}

impl Week {
    /// Fills the tiles of the days in `days` that are in the week: those on
    /// which something was done.
    #[must_use]
    pub fn marked(mut self, days: impl IntoIterator<Item = Date>) -> Week {
        self.marked = days.into_iter().filter(|day| self.days.contains(day)).collect();
        self.marked.sort_unstable();
        self.marked.dedup();
        self
    }
}

impl<C> IntoElement<C> for Week {
    fn into_element(self) -> Element<C> {
        let days = self.days.iter().map(|&day| (day, self.marked.contains(&day))).collect();
        let kind = WeekKind { days, today: today() };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct WeekKind {
    /// The days in order, and whether each is marked.
    days: Vec<(Date, bool)>,
    today: Date,
}

impl ElementKind for WeekKind {
    fn name(&self) -> &'static str {
        "week"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let direction = Direction::LeftToRight;
        Box::new(WeekWidget { kind: self.clone(), letters: Vec::new(), direction })
    }
}

struct WeekWidget {
    kind: WeekKind,
    letters: Vec<Arc<Laid>>,
    /// The way the region reads, as the last layout found it, which the
    /// tiles' places follow.
    direction: Direction,
}

impl WeekWidget {
    /// The tile of the day at `at`, from the widget's top left.
    fn tile(&self, at: usize) -> Rect {
        let last = self.kind.days.len() - 1;
        let at = if self.direction == Direction::RightToLeft { last - at } else { at };
        Rect::new(Point::new(at as f64 * (TILE + GAP), ROOM), Size::new(TILE, TILE))
    }
}

impl AnyWidget for WeekWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<WeekKind>() else { return };
        if *kind != self.kind {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.direction = cx.inherited.direction;
        let letter = |&(day, marked): &(Date, bool)| {
            let weight = if marked { Weight::Semibold } else { Weight::Regular };
            let words = cx.env().text(&format::weekday(day.weekday(), Width::Narrow));
            cx.line(&words, &TextStyle::body().size(LETTER).weight(weight), None)
        };
        self.letters = self.kind.days.iter().map(letter).collect();
        let days = self.kind.days.len() as f64;
        room.fit(Size::new(days * (TILE + GAP) - GAP, TILE + 2.0 * ROOM))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        for (at, (&(day, marked), letter)) in self.kind.days.iter().zip(&self.letters).enumerate() {
            let place = placed(cx.bounds(), self.tile(at));
            let is_today = day == self.kind.today;
            let ink = if marked {
                let fill = cx.color(Token::Highlight);
                painter.fill(&RoundedRect::new(place, CORNER), fill);
                clearer_on(fill, [cx.color(Token::Text), cx.color(Token::Background)])
            } else {
                let edge = RoundedRect::new(place.inset(0.5), CORNER);
                painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
                cx.color(if is_today { Token::Text } else { Token::Muted })
            };
            if is_today {
                let ring = RoundedRect::new(place.outset(RING_FROM), CORNER + RING_FROM);
                painter.stroke(&ring, cx.color(Token::Highlight), &StrokeStyle::new(RING));
            }
            letter.paint(painter, centered(letter, place), ink, Antialias::Gray);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Grid);
        if let Some((first, _)) = self.kind.days.first() {
            let first = format::date(*first, DateStyle::Long);
            node.set_name(Text::message("dukui-week-of").arg("day", first));
        }
        for (at, &(day, marked)) in self.kind.days.iter().enumerate() {
            let mut cell = access::Node::default();
            cell.set_role(Role::GridCell);
            cell.set_name(format::date(day, DateStyle::Full));
            cell.set_position(at + 1, self.kind.days.len());
            if day == self.kind.today {
                cell.add_to_description([Text::message("dukui-calendar-today")]);
            }
            if marked {
                cell.add_to_description([Text::message("dukui-calendar-marked")]);
            }
            node.add_part(day_key(day), placed(cx.bounds(), self.tile(at)), cell);
        }
    }
}
