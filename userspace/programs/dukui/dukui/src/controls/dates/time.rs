// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `time_field(time, make)`: a time of day in the person's hour cycle, edited
//! as `date_field` edits a day, with no calendar.

use std::marker::PhantomData;
use std::rc::Rc;

use super::field::{FieldKind, today_and_cycle};
use super::parts::Value;
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::time::Time;
use crate::widget::value_command;

/// A field of a time of day, as `time_field(time, make)` makes it.
pub struct TimeField<C, G> {
    time: Time,
    command: G,
    send: Rc<dyn Fn(Time) -> G>,
    seconds: bool,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A field showing `time`, whose change sends the command `make` gives for
/// the time.
///
/// # Panics
///
/// As [`date_field`](super::date_field).
#[track_caller]
pub fn time_field<C, G>(time: Time, make: impl Fn(Time) -> G + 'static) -> TimeField<C, G>
where
    G: Commands + SetsValue<Time>,
{
    let command = value_command(time, &make);
    TimeField {
        time,
        command,
        send: Rc::new(make),
        seconds: false,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> TimeField<C, G> {
    /// Shows the seconds, which the person then edits too.
    #[must_use]
    pub fn seconds(mut self) -> TimeField<C, G> {
        self.seconds = true;
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Time>> IntoElement<C> for TimeField<C, G> {
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let (send, time) = (self.send, self.time);
        let (today, cycle) = today_and_cycle();
        let kind = FieldKind {
            value: Value::Time(time),
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(move |value| {
                let time = match value {
                    Value::Time(time) => time,
                    Value::Date(_) | Value::Range(..) => time,
                };
                Act::new(Rc::new(send(time)), route)
            }),
            reach: None,
            seconds: self.seconds,
            shortcuts: Rc::from([]),
            today,
            cycle,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}
