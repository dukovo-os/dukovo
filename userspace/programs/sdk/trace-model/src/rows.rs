// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A row of things in time, and what of it a picture of any stretch can
//! show.
//!
//! A row may have millions of things and a picture has some hundred
//! columns, so most of them share theirs. [`Row::bars`] gives one bar for
//! each thing that is wider than a column, and one for all the others that
//! begin in the same. It finds both by halving and by a tree of what each
//! block of things reaches, so its time goes with the columns.

use super::{Thing, Time, Trace};

/// How many things, or blocks of them, a block has.
const FAN: usize = 16;

/// How many bars are given for each column at most: things of several
/// threads lie over each other in one row.
const BARS_EACH: usize = 4;

/// How many things are looked at to find the one on top of a place.
const TOP_MOST: usize = 256;

/// A [`Thing`] in four bytes: its kind in the upper two bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Packed(u32);

/// The bits of the number in a [`Packed`].
const NUMBER: u32 = (1 << 30) - 1;

// Every thing that a trace keeps has a number that fits.
const _: () = {
    let kinds = [super::CALLS_MOST, super::SPANS_MOST, super::FRAMES_MOST];
    let mut at = 0;
    while at < kinds.len() {
        assert!(kinds[at] <= NUMBER as usize);
        at += 1;
    }
};

impl From<Thing> for Packed {
    fn from(thing: Thing) -> Packed {
        let (kind, number) = match thing {
            Thing::Call(number) => (0, number),
            Thing::Span(number) => (1, number),
            Thing::Frame(number) => (2, number),
            Thing::Wait(number) => (3, number),
        };
        Packed(kind << 30 | number & NUMBER)
    }
}

impl From<Packed> for Thing {
    fn from(Packed(packed): Packed) -> Thing {
        let number = packed & NUMBER;
        match packed >> 30 {
            0 => Thing::Call(number),
            1 => Thing::Span(number),
            2 => Thing::Frame(number),
            _ => Thing::Wait(number),
        }
    }
}

/// The most that any thing of a block has.
#[derive(Clone, Copy, Debug, Default)]
struct Reach {
    /// The latest end.
    end: u64,
    /// The longest time.
    took: u64,
}

impl Reach {
    fn of(time: &Time) -> Reach {
        Reach { end: time.end, took: time.end - time.start }
    }

    fn with(self, other: Reach) -> Reach {
        Reach { end: self.end.max(other.end), took: self.took.max(other.took) }
    }
}

/// What a picture shows of a row in one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// Where it begins, in columns from the start of the stretch.
    pub start: f64,
    /// Where it ends.
    pub end: f64,
    /// The thing, or the first of those in it.
    pub thing: Thing,
    /// How many things it stands for: more than one when they are narrower
    /// than a column and begin in the same.
    pub count: usize,
}

/// Things in the order of their beginning.
#[derive(Debug, Default)]
pub struct Row {
    things: Vec<Packed>,
    /// What each [`FAN`] things reach, then what each [`FAN`] of those do,
    /// and so on.
    reach: Vec<Vec<Reach>>,
}

impl Row {
    /// The row of `things`, which are in the order of their beginning.
    pub(crate) fn of(things: Vec<Packed>, trace: &Trace) -> Row {
        let all = |of: &[Reach]| of.iter().copied().fold(Reach::default(), Reach::with);
        let mut reach: Vec<Vec<Reach>> = Vec::new();
        if things.len() > FAN {
            let of_things = things.chunks(FAN).map(|block| {
                let reach = block.iter().map(|&thing| Reach::of(&trace.time(thing.into())));
                reach.fold(Reach::default(), Reach::with)
            });
            reach.push(of_things.collect());
        }
        while let Some(last) = reach.last().filter(|last| last.len() > FAN) {
            reach.push(last.chunks(FAN).map(all).collect());
        }
        Row { things, reach }
    }

    /// The row of those that `keep` holds for.
    pub(crate) fn filtered(&self, trace: &Trace, keep: impl Fn(Thing) -> bool) -> Row {
        let things = self.things.iter().copied().filter(|&thing| keep(thing.into()));
        Row::of(things.collect(), trace)
    }

    /// How many things it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.things.len()
    }

    /// Whether it has none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.things.is_empty()
    }

    /// The thing at `at`.
    #[must_use]
    pub fn get(&self, at: usize) -> Option<Thing> {
        self.things.get(at).map(|&thing| thing.into())
    }

    /// All things.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = Thing> + '_ {
        self.things.iter().map(|&thing| thing.into())
    }

    /// Where `thing` is in the row, if it is.
    #[must_use]
    pub fn position(&self, trace: &Trace, thing: Thing) -> Option<usize> {
        let began = trace.time(thing).start;
        let from = self.first_from(trace, began);
        let same = self.things[from..].iter().take_while(|&&at| start(trace, at) == began);
        same.zip(from..).find(|&(&at, _)| Thing::from(at) == thing).map(|(_, at)| at)
    }

    /// The place of the first thing that begins at `time` or after.
    #[must_use]
    pub fn first_from(&self, trace: &Trace, time: u64) -> usize {
        self.things.partition_point(|&thing| start(trace, thing) < time)
    }

    /// The places of the things that begin in `time`.
    #[must_use]
    pub fn within(&self, trace: &Trace, time: &Time) -> std::ops::Range<usize> {
        self.first_from(trace, time.start)..self.first_from(trace, time.end)
    }

    /// The places of the things that were going on at `time`, which began
    /// before it.
    pub fn going_on(&self, trace: &Trace, time: u64) -> impl Iterator<Item = usize> {
        let mut from = 0;
        let before = self.first_from(trace, time);
        std::iter::from_fn(move || {
            let found = self.next(trace, from..before, |reach| reach.end > time)?;
            from = found + 1;
            Some(found)
        })
    }

    /// The thing on top of the others somewhere in `time`: the one that
    /// began last.
    #[must_use]
    pub fn top(&self, trace: &Trace, time: &Time) -> Option<Thing> {
        let last = self.first_from(trace, time.end.max(time.start + 1));
        let is_in = |reach: Reach| reach.end > time.start;
        let near = (last.saturating_sub(TOP_MOST)..last).rev();
        let near = near.into_iter().find(|&at| is_in(self.reach(trace, at)));
        near.or_else(|| self.next(trace, 0..last, is_in)).and_then(|at| self.get(at))
    }

    /// Gives `each` the bars that show `time` in `columns` columns, in the
    /// order they are drawn in. Nothing for no time and for no columns.
    pub fn bars(&self, trace: &Trace, time: &Time, columns: u32, mut each: impl FnMut(Bar)) {
        let length = time.end.saturating_sub(time.start);
        if length == 0 || columns == 0 {
            return;
        }
        let in_columns = |ns: u64| ns as f64 * f64::from(columns) / length as f64;
        let place = |at: u64| in_columns(at.clamp(time.start, time.end) - time.start);
        // A column has no less than a nanosecond.
        let column = (length / u64::from(columns)).max(1);
        let mut left = (columns as usize).saturating_mul(BARS_EACH);
        let mut give = |at: usize, count: usize| {
            left = left.saturating_sub(1);
            if let Some(thing) = self.get(at) {
                let whole = trace.time(thing);
                each(Bar { start: place(whole.start), end: place(whole.end), thing, count });
            }
            left > 0
        };

        let first = self.first_from(trace, time.start);
        let mut at = 0;
        while let Some(found) = self.next(trace, at..first, |reach| reach.end > time.start) {
            if !give(found, 1) {
                return;
            }
            at = found + 1;
        }
        let last = self.first_from(trace, time.end);
        let is_wide = |reach: Reach| reach.took >= column;
        let mut at = first;
        while at < last {
            // Those that begin in the same column as this one.
            let into = (start(trace, self.things[at]) - time.start) / column;
            let until = time.start.saturating_add((into + 1).saturating_mul(column));
            let next = self.first_after(trace, at, last, until);
            let narrow = (at..next).find(|&at| !is_wide(self.reach(trace, at)));
            let mut wide = 0;
            let mut from = at;
            while let Some(found) = self.next(trace, from..next, is_wide) {
                if wide >= BARS_EACH {
                    break;
                }
                wide += 1;
                from = found + 1;
            }
            if let Some(narrow) = narrow
                && !give(narrow, (next - at).saturating_sub(wide).max(1))
            {
                return;
            }
            let mut from = at;
            for _ in 0..wide {
                let Some(found) = self.next(trace, from..next, is_wide) else { break };
                if !give(found, 1) {
                    return;
                }
                from = found + 1;
            }
            at = next;
        }
    }

    fn reach(&self, trace: &Trace, at: usize) -> Reach {
        self.get(at).map_or(Reach::default(), |thing| Reach::of(&trace.time(thing)))
    }

    /// The first of `from..to` that begins at `time` or after: looked for in
    /// steps that double, as it is near.
    fn first_after(&self, trace: &Trace, from: usize, to: usize, time: u64) -> usize {
        let mut step = 1;
        let mut low = from;
        while low + step < to && start(trace, self.things[low + step]) < time {
            low += step;
            step *= 2;
        }
        let high = (low + step).min(to);
        low + self.things[low..high].partition_point(|&thing| start(trace, thing) < time)
    }

    /// The first place in `among` whose thing `wanted` holds for. It holds
    /// for a block that has such a thing.
    fn next(
        &self,
        trace: &Trace,
        among: std::ops::Range<usize>,
        wanted: impl Fn(Reach) -> bool,
    ) -> Option<usize> {
        let mut at = among.start;
        while at < among.end {
            // The largest block that begins here and has none is passed.
            let mut pass = 0;
            let mut size = FAN;
            for level in &self.reach {
                match level.get(at / size) {
                    Some(&reach) if at.is_multiple_of(size) && !wanted(reach) => pass = size,
                    _ => break,
                }
                size *= FAN;
            }
            if pass == 0 {
                if wanted(self.reach(trace, at)) {
                    return Some(at);
                }
                pass = 1;
            }
            at += pass;
        }
        None
    }
}

/// When `thing` began.
fn start(trace: &Trace, thing: Packed) -> u64 {
    trace.time(thing.into()).start
}

#[cfg(test)]
mod tests;
