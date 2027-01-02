// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a chart gets from what it showed to other data (section 13.5 of the
//! design, "Motion"): bars, points and slices go to their new places over the
//! medium time of the theme, and a line bends to its new form.
//!
//! The axes, the words and what the pointer finds are of the new data at
//! once; only what is painted is on the way. A chart moves where each thing
//! in it has one thing to go to: as many as before, with a bar, a square and
//! an item of a line in the same place along. A window onto readings that go
//! on has others at each step, and just shows them.
//!
//! Data that comes in quick turns would never arrive, so a state that comes
//! sooner than twice the medium time after the last shows at once as well.
//! The person's own choice of less motion has everything show at once.

use std::time::Duration;

use dukui_render::motion::{MEDIUM, ease};

use super::mark::Shape;
use super::model::{Model, Slice};
use super::reduce::{Block, Cut, Dot, Drawn};
use super::scale::Extent;
use super::widget::Cuts;

/// How long after a state the next one moves.
const REST: Duration = Duration::from_millis(2 * MEDIUM.as_millis() as u64);

/// The time between two steps, a frame of most displays.
const STEP: Duration = Duration::from_millis(16);

/// The way of a chart to the state its view gave it last.
#[derive(Default)]
pub(super) struct Moves {
    /// The state it leaves, while it moves.
    from: Option<Cuts>,
    /// Whether the last state came so lately that the next one just shows.
    /// The clock ends that once, and wakes nobody for a chart that rests.
    waits: bool,
    /// When the last state came, on the window's clock; none until the
    /// clock reached it.
    since: Option<Duration>,
    /// How long ago that was when the clock last reached it.
    ran: Duration,
    /// What it shows on the way.
    drawn: Vec<Drawn>,
    slices: Vec<Slice>,
}

impl Moves {
    /// The chart shows `to` in place of `from`: over time, or, for one who
    /// has less motion, at once. The same data again changes nothing.
    pub(super) fn begin(&mut self, from: Cuts, to: &Cuts, less_motion: bool) {
        if less_motion {
            *self = Moves::default();
            return;
        }
        // The first state has nothing to come from, and nobody waits for it.
        if from.to.is_none() || is_same(&from, to) {
            return;
        }
        let is_soon = std::mem::replace(&mut self.waits, true);
        (self.since, self.ran) = (None, Duration::ZERO);
        self.from = (!is_soon && can_move(&from, to)).then_some(from);
    }

    /// Sets what shows on the way to `to` at the time the clock last told.
    pub(super) fn show(&mut self, to: &Cuts) {
        (self.drawn, self.slices) = (Vec::new(), Vec::new());
        let Some(from) = &self.from else { return };
        let (Some(old), Some(new)) = (&from.to, &to.to) else { return };
        let part = ease(self.ran.as_secs_f64() / MEDIUM.as_secs_f64());
        let ends = from.of.series.iter().map(|series| series.on_end);
        let pairs = from.drawn.iter().zip(&to.drawn).zip(ends);
        self.drawn =
            pairs.map(|((from, to), on_end)| between(from, to, (old, new), on_end, part)).collect();
        let slices = from.of.slices.iter().zip(&to.of.slices);
        self.slices = slices
            .map(|(from, to)| Slice {
                start: mixed(from.start, to.start, part),
                sweep: mixed(from.sweep, to.sweep, part),
                ..to.clone()
            })
            .collect();
    }

    /// The series and the slices on the way; none while nothing moves.
    pub(super) fn shown(&self) -> Option<(&[Drawn], &[Slice])> {
        self.from.is_some().then_some((&self.drawn, &self.slices))
    }

    pub(super) fn due(&self) -> Option<Duration> {
        if !self.waits {
            return None;
        }
        let Some(since) = self.since else { return Some(Duration::ZERO) };
        Some(since + if self.from.is_some() { self.ran + STEP } else { REST })
    }

    /// The window's clock reached `now`. Returns whether the chart moved.
    pub(super) fn tick(&mut self, now: Duration) -> bool {
        if !self.waits {
            return false;
        }
        self.ran = now.saturating_sub(*self.since.get_or_insert(now));
        self.waits = self.ran < REST;
        let moved = self.from.is_some();
        if self.ran >= MEDIUM {
            self.from = None;
        }
        moved
    }

    /// Ends the way. Returns whether the chart was on it.
    #[cfg(feature = "testing")]
    pub(super) fn settle(&mut self) -> bool {
        self.waits = false;
        self.from.take().is_some()
    }
}

/// Whether both draw the same, but for the size they do it in.
fn is_same(from: &Cuts, to: &Cuts) -> bool {
    let (Some(old), Some(new)) = (&from.to, &to.to) else { return false };
    let turns = |cuts: &Cuts| -> Vec<(f64, f64)> {
        cuts.of.slices.iter().map(|slice| (slice.start, slice.sweep)).collect()
    };
    (old.along, old.up, old.up_end) == (new.along, new.up, new.up_end)
        && from.drawn == to.drawn
        && turns(from) == turns(to)
}

/// Whether each thing that `from` draws has one in `to` to go to.
fn can_move(from: &Cuts, to: &Cuts) -> bool {
    let (Some(old), Some(new)) = (&from.to, &to.to) else { return false };
    let keys = |model: &Model| -> Vec<_> {
        model.along.categories.iter().map(|category| category.key.clone()).collect()
    };
    let series = from.of.series.iter().zip(&to.of.series);
    let slices = from.of.slices.iter().zip(&to.of.slices);
    old.flat == new.flat
        && keys(&from.of) == keys(&to.of)
        && from.of.series.len() == to.of.series.len()
        && from.of.slices.len() == to.of.slices.len()
        && slices.into_iter().all(|(from, to)| from.name == to.name && from.level == to.level)
        && from.drawn.len() == to.drawn.len()
        && series.zip(from.drawn.iter().zip(&to.drawn)).all(|((one, other), (from, to))| {
            (one.shape, &one.name, one.on_end) == (other.shape, &other.name, other.on_end)
                && has_pairs(one.shape, from, to)
        })
}

/// Whether the items of a series of `shape` go to one another.
fn has_pairs(shape: Shape, from: &Drawn, to: &Drawn) -> bool {
    match (from, to) {
        (Drawn::Runs(from), Drawn::Runs(to)) => {
            from.len() == to.len()
                && from.iter().zip(to).all(|(from, to)| {
                    from.len() == to.len()
                        && from.iter().zip(to).all(|(from, to)| from.along == to.along)
                })
        }
        (Drawn::Blocks(from), Drawn::Blocks(to)) => {
            let stays = |(from, to): (&Block, &Block)| {
                from.step == to.step && (shape == Shape::Point || from.along == to.along)
            };
            from.len() == to.len() && from.iter().zip(to).all(stays)
        }
        // The cells of a density stand for others each time.
        _ => false,
    }
}

fn mixed(from: f64, to: f64, part: f64) -> f64 {
    from + (to - from) * part
}

/// The series `part` of the way from one to the other, each cut to its own
/// axes: a thing leaves the place on the screen that it had, though the axes
/// under it are other ones.
fn between(from: &Drawn, to: &Drawn, (old, new): (&Cut, &Cut), on_end: bool, part: f64) -> Drawn {
    let up = if on_end { (&old.up_end, &new.up_end) } else { (&old.up, &new.up) };
    let on = |(old, new): (&Extent, &Extent), from: f64, to: f64| {
        let way = new.value(mixed(old.fraction(from), new.fraction(to), part));
        // What has no place on an axis is where it is to be.
        if way.is_finite() { way } else { to }
    };
    let along = (&old.along, &new.along);
    match (from, to) {
        (Drawn::Runs(from), Drawn::Runs(to)) => {
            let dot = |(from, to): (&Dot, &Dot)| Dot {
                along: on(along, from.along, to.along),
                low: on(up, from.low, to.low),
                high: on(up, from.high, to.high),
            };
            let run = |(from, to): (&Vec<Dot>, &Vec<Dot>)| from.iter().zip(to).map(dot).collect();
            Drawn::Runs(from.iter().zip(to).map(run).collect())
        }
        (Drawn::Blocks(from), Drawn::Blocks(to)) => {
            let block = |(from, to): (&Block, &Block)| Block {
                step: to.step,
                along: on(along, from.along, to.along),
                end: on(along, from.end, to.end),
                low: on(up, from.low, to.low),
                high: on(up, from.high, to.high),
            };
            Drawn::Blocks(from.iter().zip(to).map(block).collect())
        }
        _ => to.clone(),
    }
}
