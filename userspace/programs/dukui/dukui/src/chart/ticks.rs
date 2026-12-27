// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the ticks of an axis stand and how each reads: round numbers,
//! powers of ten, and for time the steps a person counts in, in their zone
//! and from their first day of the week (section 13.5 of the design).

use std::time::Duration;

use super::place::Counts;
use super::place::sealed::Placed;
use super::scale::{Extent, round_step, whole_step};
use crate::Text;
use crate::format::{self, DurationStyle, Width};
use crate::time::steps::{DAY, HOUR, TimeStep};
use crate::time::{Date, DateTime};

pub(super) use crate::time::steps::Wall;

/// The most ticks an axis is given: more than any screen has room for.
const MOST: usize = 200;

/// Says where the ticks of an axis stand, in place of round values.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticks(pub(super) Stand);

/// Where ticks stand.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stand {
    Every(f64),
    At(Vec<f64>),
}

impl Ticks {
    /// One every `step`, counted from zero, or for an axis of days from the
    /// first: a number, or a `Duration` on an axis of moments or lengths of
    /// time. A step too small for the room is taken several times over.
    #[must_use]
    #[expect(clippy::needless_pass_by_value, reason = "an app writes `every(2)`")]
    pub fn every<P: super::Place>(step: P) -> Ticks {
        Ticks(Stand::Every(step.number()))
    }

    /// At `values` alone.
    #[must_use]
    pub fn at<P: super::Place>(values: impl IntoIterator<Item = P>) -> Ticks {
        Ticks(Stand::At(values.into_iter().map(|value| value.number()).collect()))
    }
}

/// The unit that the ticks of an axis step by, which says how they read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// By a number.
    Number,
    /// Lengths of time by less than a second.
    Parts,
    /// Lengths of time by whole seconds.
    Seconds,
    /// Days and moments by a step of the clock or the calendar.
    Time(TimeStep),
}

impl Step {
    /// That of lengths of so many `seconds`.
    fn of_seconds(seconds: f64) -> Step {
        if seconds % 1.0 == 0.0 { Step::Seconds } else { Step::Parts }
    }

    /// That of moments so many `seconds` after midnight.
    fn of_clock(seconds: f64) -> Step {
        Step::Time(TimeStep::Clock(if seconds % 60.0 == 0.0 { 60 } else { 1 }))
    }
}

/// An axis's ticks.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stops {
    pub(super) at: Vec<f64>,
    pub(super) step: Step,
}

/// The least step for lengths of time that is no less than `least` seconds:
/// a clock's up to half a day, and round parts of a second and round numbers
/// of hours about them.
pub(super) fn length_step(least: f64) -> f64 {
    if least <= 0.5 {
        return round_step(least);
    }
    match TimeStep::at_least(least).0 {
        TimeStep::Clock(seconds) => f64::from(seconds),
        _ => round_step(least / f64::from(HOUR)) * f64::from(HOUR),
    }
}

/// The ticks of `extent`, at most `room` of them.
pub(super) fn ticks(extent: &Extent, counts: Counts, room: usize, wall: Wall) -> Stops {
    let room = room.clamp(1, MOST);
    let least = extent.width() / room as f64;
    let unit = |by| if counts == Counts::Lengths { Step::of_seconds(by) } else { Step::Number };
    if let Some(step) = extent.step {
        let by = step * thinned((extent.width() / step).round() as usize, room) as f64;
        return multiples(extent, by, unit(by));
    }
    match counts {
        Counts::Categories => categories(extent, room),
        Counts::Numbers | Counts::Whole if extent.log => powers(extent, room),
        Counts::Numbers => multiples(extent, round_step(least), Step::Number),
        Counts::Whole => multiples(extent, whole_step(least), Step::Number),
        Counts::Lengths => {
            let by = length_step(least);
            multiples(extent, by, unit(by))
        }
        Counts::Days => days(extent, TimeStep::at_least(least.max(1.0) * f64::from(DAY)).0, wall),
        Counts::Moments => {
            let step = TimeStep::at_least(least).0;
            Stops { at: step.moments(extent.low, extent.high, wall), step: Step::Time(step) }
        }
    }
}

/// How many of `steps` steps go from one tick to the next so that there are
/// at most `room` of these and one at each end.
fn thinned(steps: usize, room: usize) -> usize {
    (1..steps).find(|times| steps.is_multiple_of(*times) && steps / times <= room).unwrap_or(steps)
}

/// The ticks that `stand` asks for, at most `room` of them. Steps of days
/// are counted from the day of `first`, the first of the data, and steps of
/// moments from the midnight before it.
pub(super) fn asked(
    extent: &Extent,
    counts: Counts,
    stand: &Stand,
    room: usize,
    (first, wall): (f64, Wall),
) -> Stops {
    let none = Stops { at: Vec::new(), step: Step::Number };
    let every = match stand {
        Stand::At(values) => {
            let at = values.iter().copied().filter(|value| extent.contains(*value)).collect();
            let step = match counts {
                Counts::Days => Step::Time(TimeStep::Days(1)),
                Counts::Moments => {
                    let rest = values.iter().map(|at| at.rem_euclid(60.0)).fold(0.0, f64::max);
                    Step::of_clock(rest)
                }
                Counts::Lengths => {
                    let finest = |step: Step| values.iter().any(|at| Step::of_seconds(*at) == step);
                    if finest(Step::Parts) { Step::Parts } else { Step::Seconds }
                }
                _ => Step::Number,
            };
            return Stops { at, step };
        }
        Stand::Every(every) if *every > 0.0 && every.is_finite() => *every,
        Stand::Every(_) => return none,
    };
    let by = every * (extent.width() / every / room.clamp(1, MOST) as f64).ceil().max(1.0);
    let from_first = |first: f64, step: Step| {
        let shifted = Extent { low: extent.low - first, high: extent.high - first, ..*extent };
        let mut stops = multiples(&shifted, by, step);
        stops.at.iter_mut().for_each(|at| *at += first);
        stops
    };
    match counts {
        Counts::Days => from_first(first.ceil(), Step::Time(TimeStep::Days(1))),
        Counts::Lengths => multiples(extent, by, Step::of_seconds(by)),
        Counts::Moments => {
            let Some(day) = wall.date(first) else { return none };
            let days = by / f64::from(DAY);
            if days.fract() == 0.0 {
                let dates = (0..).map(|index| day.plus_days(index * days as i64));
                let (begin, end) = (extent.low, extent.high);
                let at = dates.map(|date| wall.begins(date)).take(2 * MOST);
                let at = at.skip_while(|at| *at < begin).take_while(|at| *at <= end).collect();
                Stops { at, step: Step::Time(TimeStep::Days(1)) }
            } else if by >= 1.0 && f64::from(DAY) % by == 0.0 {
                // It goes into a day, so its hours are the clock's.
                let step = TimeStep::Clock(by as u32);
                Stops { at: step.moments(extent.low, extent.high, wall), step: Step::Time(step) }
            } else {
                from_first(wall.begins(day), Step::of_clock(by))
            }
        }
        _ => multiples(extent, by, Step::Number),
    }
}

/// Every multiple of `by` within `extent`.
fn multiples(extent: &Extent, by: f64, step: Step) -> Stops {
    let slack = by * 1e-9;
    let first = ((extent.low - slack) / by).ceil();
    let mut at: Vec<f64> = (0..=2 * MOST)
        .map(|index| (first + index as f64) * by)
        .take_while(|value| *value <= extent.high + slack)
        // Zero, not what the division left of it.
        .map(|value| if value.abs() < slack { 0.0 } else { value })
        .collect();
    // Steps smaller than the last place of a large number lead nowhere.
    at.dedup();
    Stops { at, step }
}

/// Every power of ten within `extent`, or every other one; and 2 and 5 times
/// each where there are few.
fn powers(extent: &Extent, room: usize) -> Stops {
    let (first, last) = (extent.low.log10().floor(), extent.high.log10().ceil());
    let count = (last - first).max(1.0) as usize;
    let every = count.div_ceil(room);
    let times: &[f64] = if count <= 2 && room >= 3 * count { &[1.0, 2.0, 5.0] } else { &[1.0] };
    let powers = (0..=count).step_by(every).map(|power| 10_f64.powf(first + power as f64));
    let slack = 1e-9;
    let at = powers
        .flat_map(|power| times.iter().map(move |times| times * power))
        .filter(|at| (extent.low * (1.0 - slack)..=extent.high * (1.0 + slack)).contains(at))
        .collect();
    Stops { at, step: Step::Number }
}

/// Each category within `extent`, or every other one, every third.
fn categories(extent: &Extent, room: usize) -> Stops {
    let (first, last) =
        (extent.low.ceil().max(0.0) as usize, extent.high.floor().max(0.0) as usize);
    let every = (last + 1).saturating_sub(first).div_ceil(room).max(1);
    Stops {
        at: (first..=last).step_by(every).map(|place| place as f64).collect(),
        step: Step::Number,
    }
}

/// Days, weeks, months, quarters or years.
fn days(extent: &Extent, step: TimeStep, wall: Wall) -> Stops {
    let Some(first) = Date::of_number(extent.low.ceil()) else {
        return Stops { at: Vec::new(), step: Step::Time(step) };
    };
    let days = step.dates(first, wall).map(|date| date.number());
    let mut at: Vec<f64> =
        days.skip_while(|day| *day < extent.low).take_while(|day| *day <= extent.high).collect();
    // The last day of the calendar is met many times.
    at.dedup();
    Stops { at, step: Step::Time(step) }
}

/// How the tick at `value` reads, on the axis `extent` whose ticks `step`
/// so.
pub(super) fn words(value: f64, counts: Counts, step: Step, extent: &Extent, wall: Wall) -> Text {
    match (counts, step) {
        (Counts::Lengths, Step::Parts) => parts(value, extent.high),
        (Counts::Lengths, _) => clock(value),
        (Counts::Days, Step::Time(step)) => match Date::of_number(value) {
            // Seven days or fewer are told by their weekdays.
            Some(date)
                if matches!(step, TimeStep::Days(_))
                    && extent.high.floor() - extent.low.ceil() < 7.0 =>
            {
                format::weekday(date.weekday(), Width::Short)
            }
            Some(date) => step.name_of_day(date),
            None => number(value),
        },
        (Counts::Moments, Step::Time(step)) => match DateTime::of_number(value) {
            Some(moment) => step.name(moment, wall),
            None => number(value),
        },
        _ => number(value),
    }
}

/// A length of `seconds` as a clock counts it.
fn clock(seconds: f64) -> Text {
    let length = Duration::try_from_secs_f64(seconds).unwrap_or_default();
    format::duration(length, DurationStyle::Clock)
}

/// A length of `seconds` with its parts, among lengths of up to `most`: in
/// milliseconds when all are less than a second.
fn parts(seconds: f64, most: f64) -> Text {
    if most < 1.0 {
        return Text::message("dukui-chart-milliseconds").arg("value", close(seconds * 1e3));
    }
    Text::message("dukui-chart-seconds").arg("value", close(seconds))
}

/// A length of `seconds` among lengths of up to `most`, as it is read out: a
/// clock counts whole seconds, which says little of a length of a few.
pub(super) fn length(seconds: f64, most: f64) -> Text {
    if most >= 60.0 || (most >= 1.0 && seconds.fract() == 0.0) {
        return clock(seconds);
    }
    parts(rounded(seconds, most / 25.0), most)
}

/// `value` as close as amounts that lie `spread` apart are told by.
pub(super) fn rounded(value: f64, spread: f64) -> f64 {
    let near = (spread / 4.0).log10().floor();
    if !(-300.0..300.0).contains(&near) {
        return value;
    }
    let step = 10_f64.powf(near);
    (value / step).round() * step
}

/// `value` without what the count in floats left behind its last place: 0.3,
/// not 0.30000000000000004.
fn close(value: f64) -> f64 {
    let near = value.abs().max(1e-300).log10().floor() as i32;
    let places = 10_f64.powi(12 - near.clamp(-200, 200));
    let rounded = (value * places).round() / places;
    if rounded.is_finite() { rounded } else { value }
}

/// `value` in the person's digits.
pub(super) fn number(value: f64) -> Text {
    Text::message("dukui-chart-number").arg("value", close(value))
}
