// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `date_field(date, make)`, `time_field(time, make)` and
//! `date_range_field(range, make)`: a day, a time of day, or a first and a
//! last day, each written as the person's formats write it and edited part by
//! part.
//!
//! A part (the month, the day, the year, the hour) is current at a time: Left
//! and Right go between parts, Up and Down step the current one, digits and
//! a month's first letters type into it. A field of days has a button, and
//! Alt+Down or F4, that open a calendar. `parts.rs` holds what the parts are
//! and what an edit of one gives, `field.rs` the box, its keys and the screen
//! reader, `range.rs` the calendar. When a field shows the wrong words, start
//! at `parts::write`.

mod field;
mod parts;
mod range;
mod time;

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;

use field::{FieldKind, today_and_cycle};
use parts::{Reach, Value, reach_of};
pub use time::{TimeField, time_field};

use crate::Text;
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::time::Date;
use crate::widget::value_command;

/// A choice of days that a range's calendar offers under its months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RangeShortcut {
    /// That many days, the last of them today.
    LastDays(u16),
    /// From the first day of today's month to today.
    ThisMonth,
}

impl RangeShortcut {
    /// What it reads as.
    fn words(self) -> Text {
        match self {
            RangeShortcut::LastDays(days) => {
                Text::message("dukui-date-last-days").arg("count", f64::from(days))
            }
            RangeShortcut::ThisMonth => Text::message("dukui-date-this-month"),
        }
    }

    /// The first and the last day it stands for on `today`.
    fn days(self, today: Date) -> (Date, Date) {
        let first = match self {
            RangeShortcut::LastDays(days) => today.plus_days(1 - i64::from(days.max(1))),
            RangeShortcut::ThisMonth => today.first_of_month(),
        };
        (first, today)
    }
}

/// The most shortcuts a calendar offers, which keeps it on the screen.
const MOST_SHORTCUTS: usize = 6;

/// A field of a day, as `date_field(date, make)` makes it.
pub struct DateField<C, G> {
    date: Date,
    command: G,
    send: Rc<dyn Fn(Date) -> G>,
    reach: Reach,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A field showing `date`, whose change sends the command `make` gives for
/// the day.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn date_field<C, G>(date: Date, make: impl Fn(Date) -> G + 'static) -> DateField<C, G>
where
    G: Commands + SetsValue<Date>,
{
    let command = value_command(date, &make);
    DateField {
        date,
        command,
        send: Rc::new(make),
        reach: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> DateField<C, G> {
    /// Lets the person choose a day from the first of `days` to the last
    /// only: the others are dim in the calendar, and what the keys or the
    /// screen reader would set beyond them stops at them.
    #[must_use]
    pub fn range(mut self, days: RangeInclusive<Date>) -> DateField<C, G> {
        self.reach = Some(reach_of(&days));
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Date>> IntoElement<C> for DateField<C, G> {
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let send = self.send;
        let (today, cycle) = today_and_cycle();
        let kind = FieldKind {
            value: Value::Date(self.date),
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(move |value| {
                let day = value.date(0).unwrap_or(today);
                Act::new(Rc::new(send(day)), route)
            }),
            reach: self.reach,
            seconds: false,
            shortcuts: Rc::from([]),
            today,
            cycle,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

/// A field of a range of days, as `date_range_field(range, make)` makes it.
pub struct DateRangeField<C, G> {
    days: (Date, Date),
    command: G,
    send: Rc<dyn Fn(RangeInclusive<Date>) -> G>,
    reach: Reach,
    shortcuts: Vec<RangeShortcut>,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A field showing the first and the last day of `range`, whose change sends
/// the command `make` gives for the two.
///
/// # Panics
///
/// As [`date_field`].
#[track_caller]
pub fn date_range_field<C, G>(
    range: RangeInclusive<Date>,
    make: impl Fn(RangeInclusive<Date>) -> G + 'static,
) -> DateRangeField<C, G>
where
    G: Commands + SetsValue<RangeInclusive<Date>>,
{
    let command = value_command(range.clone(), &make);
    let (first, last) = reach_of(&range);
    DateRangeField {
        days: (first.min(last), first.max(last)),
        command,
        send: Rc::new(make),
        reach: None,
        shortcuts: Vec::new(),
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> DateRangeField<C, G> {
    /// As [`DateField::range`].
    #[must_use]
    pub fn range(mut self, days: RangeInclusive<Date>) -> DateRangeField<C, G> {
        self.reach = Some(reach_of(&days));
        self
    }

    /// Offers `shortcuts` under the calendar's months, six at the most.
    #[must_use]
    pub fn shortcuts(
        mut self,
        shortcuts: impl IntoIterator<Item = RangeShortcut>,
    ) -> DateRangeField<C, G> {
        self.shortcuts = shortcuts.into_iter().take(MOST_SHORTCUTS).collect();
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<RangeInclusive<Date>>> IntoElement<C>
    for DateRangeField<C, G>
{
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let send = self.send;
        let (today, cycle) = today_and_cycle();
        let kind = FieldKind {
            value: Value::Range(self.days.0, self.days.1),
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(move |value| {
                let first = value.date(0).unwrap_or(today);
                let last = value.date(1).unwrap_or(first);
                Act::new(Rc::new(send(first..=last)), route)
            }),
            reach: self.reach,
            seconds: false,
            shortcuts: self.shortcuts.into(),
            today,
            cycle,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}
