// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a trace the person looks at: which stretch of its time shows,
//! which part of that is chosen, and what the panel is about.
//!
//! The lanes and the flame graph have a place each that the arrow keys move:
//! [`Look::at`] in the lanes, and [`Look::thing`], which the panel is about
//! too, in the flame graph.

use std::sync::Arc;

use trace_model::chosen::{Block, Chosen, Part};
use trace_model::lanes::{Filter, Lanes, What};
use trace_model::rows::Row;
use trace_model::{Thing, Time, Trace};

/// The shortest stretch that fills the window: a call takes longer.
const LEAST_NS: u64 = 1_000;
/// How much shows around the first late frame as a trace is opened, and the
/// steps in which that is placed, so that the ruler begins at a round time.
const FIRST_NS: u64 = 300_000_000;
const FIRST_STEP_NS: u64 = 50_000_000;
/// How much of the time beside a thing shows when the person closes in on
/// it, as a part of its own.
const BESIDE: f64 = 0.1;

/// The rows of a trace, or what a filter left of them. A clone costs
/// nothing.
#[derive(Clone)]
pub struct Rows {
    trace: Arc<Trace>,
    kept: Option<Arc<Lanes>>,
}

impl Rows {
    /// All rows of `trace`.
    pub fn new(trace: Arc<Trace>) -> Rows {
        Rows { trace, kept: None }
    }

    /// The trace.
    pub fn trace(&self) -> &Trace {
        &self.trace
    }

    /// The rows.
    pub fn lanes(&self) -> &Lanes {
        self.kept.as_deref().unwrap_or_else(|| self.trace.lanes())
    }

    /// The rows with only what `filter` lets through. It looks at each thing
    /// of the trace.
    #[must_use]
    pub fn filtered(&self, filter: &Filter) -> Rows {
        let all = *filter == Filter::default();
        let kept = (!all).then(|| Arc::new(self.trace.lanes().filtered(&self.trace, filter)));
        Rows { trace: Arc::clone(&self.trace), kept }
    }

    /// Whether `other` are the same rows.
    pub fn is_same(&self, other: &Rows) -> bool {
        let same = match (&self.kept, &other.kept) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        same && Arc::ptr_eq(&self.trace, &other.trace)
    }

    /// The row of the lane `what`.
    pub fn of_lane(&self, what: What) -> Option<&Row> {
        let lanes = self.lanes();
        lanes.row(lanes.lanes.iter().find(|lane| lane.what == what)?)
    }
}

/// Where the arrow keys go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// To what comes next in time.
    Next,
    /// To what was before.
    Back,
    /// To the first.
    First,
    /// To the last.
    Last,
    /// To what it lies in.
    Out,
    /// To the first of what lies in it.
    In,
}

/// What of a trace the person looks at.
pub struct Look {
    rows: Rows,
    /// The numbers of the late frames, in order.
    late: Arc<[u32]>,
    filter: Filter,
    time: Time,
    chosen: Option<Chosen>,
    /// The place of the keyboard in the lanes: what was picked there last.
    at: Option<Thing>,
    thing: Option<Thing>,
    lane: Option<What>,
}

impl Look {
    /// `trace` as it is first shown: around its first late frame, with what
    /// made it late, or all of it where none is.
    pub fn new(trace: Arc<Trace>) -> Look {
        let late: Arc<[u32]> = trace
            .late()
            .filter_map(|(thing, _)| match thing {
                Thing::Frame(at) => Some(at),
                _ => None,
            })
            .collect();
        let mut look = Look {
            time: trace.whole(),
            lane: trace.lanes().lanes.first().map(|lane| lane.what),
            rows: Rows::new(trace),
            filter: Filter::default(),
            chosen: None,
            at: None,
            thing: None,
            late,
        };
        if let Some(&first) = look.late.first() {
            look.pick(Some(Thing::Frame(first)), Some(What::Frames));
            let time = look.trace().time(Thing::Frame(first));
            let middle = time.start + (time.end - time.start) / 2;
            let start = middle.saturating_sub(FIRST_NS / 2) + FIRST_STEP_NS / 2;
            let start = start / FIRST_STEP_NS * FIRST_STEP_NS;
            look.show(start..start + FIRST_NS);
        }
        look
    }

    /// The trace.
    pub fn trace(&self) -> &Trace {
        self.rows.trace()
    }

    /// Its rows, as the filter leaves them.
    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    /// The numbers of its late frames, in order.
    pub fn late(&self) -> &Arc<[u32]> {
        &self.late
    }

    /// The stretch that shows.
    pub fn time(&self) -> &Time {
        &self.time
    }

    /// The part of it that is chosen.
    pub fn chosen(&self) -> Option<&Chosen> {
        self.chosen.as_ref()
    }

    /// What the lower half of the window is about: what is chosen, or all
    /// that shows.
    pub fn below(&self) -> Chosen {
        self.chosen.clone().unwrap_or_else(|| Chosen::Time(self.time.clone()))
    }

    /// What was picked last in the lanes.
    pub fn at(&self) -> Option<Thing> {
        self.at
    }

    /// What the panel is about.
    pub fn thing(&self) -> Option<Thing> {
        self.thing
    }

    /// The lane the keyboard is in.
    pub fn lane(&self) -> Option<What> {
        self.lane
    }

    /// What is looked for.
    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// Asks for only what `filter` lets through. The rows are the ones of
    /// before until [`Look::sieved`] gives the new ones. Whether it is
    /// another filter than before.
    pub fn sieve(&mut self, filter: Filter) -> bool {
        let is_new = self.filter != filter;
        self.filter = filter;
        is_new
    }

    /// Takes the rows that `filter` left, if it is still the one asked for.
    pub fn sieved(&mut self, filter: &Filter, rows: Rows) {
        if *filter == self.filter {
            self.rows = rows;
        }
    }

    /// Whether all of the trace shows, with nothing left out.
    pub fn shows_all(&self) -> bool {
        self.time == self.trace().whole() && self.filter == Filter::default()
    }

    /// Whether the whole of its time shows.
    pub fn is_far(&self) -> bool {
        self.time == self.trace().whole()
    }

    /// Whether no less of it can show.
    pub fn is_near(&self) -> bool {
        self.length() <= LEAST_NS.min(self.trace().whole().end)
    }

    fn length(&self) -> u64 {
        self.time.end - self.time.start
    }

    /// Shows `time`, moved and cut to where the trace is.
    pub fn show(&mut self, time: Time) {
        let whole = self.trace().whole().end;
        let length = time.end.saturating_sub(time.start).max(LEAST_NS).min(whole);
        let start = time.start.min(whole - length);
        self.time = start..start + length;
    }

    /// Shows all of the time.
    pub fn show_whole(&mut self) {
        self.time = self.trace().whole();
    }

    /// Shows `times` as long a stretch as now, and leaves the moment at
    /// `place` where it is: 0 for the beginning of what shows, 1 for its
    /// end.
    pub fn zoom(&mut self, times: f64, place: f64) {
        let whole = self.trace().whole().end as f64;
        let place = place.clamp(0.0, 1.0);
        let old = self.length() as f64;
        let length = (old * times).clamp((LEAST_NS as f64).min(whole), whole);
        let start = (self.time.start as f64 + (old - length) * place).max(0.0) as u64;
        self.show(start..start.saturating_add(length.round() as u64));
    }

    /// Moves what shows by `times` its own length: toward the end for more
    /// than 0.
    pub fn pan(&mut self, times: f64) {
        let by = (self.length() as f64 * times).round();
        let start = (self.time.start as f64 + by).max(0.0) as u64;
        self.show(start..start.saturating_add(self.length()));
    }

    /// Shows `time` with a little of what is beside it.
    fn close_in(&mut self, time: &Time) {
        let length = (time.end - time.start).max(1);
        let beside = (length as f64 * BESIDE).ceil() as u64;
        self.show(time.start.saturating_sub(beside)..time.end.saturating_add(beside));
    }

    /// Closes in on what the panel is about, or on the chosen stretch.
    pub fn close_in_on_it(&mut self) {
        if let Some(time) = self.time_of_it() {
            self.close_in(&time);
        }
    }

    /// When that was which the person would close in on.
    pub fn time_of_it(&self) -> Option<Time> {
        let of_thing = self.thing.map(|thing| self.trace().time(thing));
        of_thing.or_else(|| self.chosen.as_ref().map(|chosen| chosen.time(self.trace())))
    }

    /// Moves what shows so that `thing` is in it, if it is not.
    fn reveal(&mut self, thing: Thing) {
        let time = self.trace().time(thing);
        if time.start < self.time.end && time.end > self.time.start {
            return;
        }
        let half = self.length() / 2;
        let start = time.start.saturating_sub(half);
        self.show(start..start + self.length());
    }

    /// Picks `thing` in the lane `lane`: the panel is about it, or about what
    /// a frame spent its time with. The stretch below is that of its frame,
    /// or its own, unless it lies in the chosen one.
    pub fn pick(&mut self, thing: Option<Thing>, lane: Option<What>) {
        self.lane = lane.or(self.lane);
        self.at = thing;
        let Some(thing) = thing else {
            self.thing = None;
            self.chosen = None;
            return;
        };
        if let Thing::Frame(at) = thing {
            self.chosen = Some(Chosen::Frame(at));
            self.thing = self.trace().cause(at).or(Some(thing));
            return;
        }
        self.thing = Some(thing);
        let time = self.trace().time(thing);
        let chosen = self.chosen.as_ref().map(|chosen| chosen.time(self.trace()));
        if chosen.is_none_or(|chosen| time.start < chosen.start || time.end > chosen.end) {
            let frame = self.trace().frame_of(thing);
            self.chosen = Some(frame.map_or(Chosen::Time(time), Chosen::Frame));
        }
    }

    /// Picks `thing` in the lower half, whose stretch stays.
    pub fn pick_below(&mut self, thing: Option<Thing>) {
        self.thing = thing;
    }

    /// Makes `lane` the one the keyboard is in, with nothing picked in it.
    pub fn enter(&mut self, lane: What) {
        self.lane = Some(lane);
        self.at = None;
    }

    /// Chooses `time`.
    pub fn choose(&mut self, time: Time) {
        self.chosen = Some(Chosen::Time(time));
        (self.at, self.thing) = (None, None);
    }

    /// Goes from thing to thing in the lane the keyboard is in. What it
    /// comes to, if there is something.
    pub fn step(&mut self, step: Step) -> Option<Thing> {
        let lane = self.lane?;
        let trace = self.rows.trace();
        let row = self.rows.of_lane(lane)?;
        let place = self.at.and_then(|at| row.position(trace, at));
        let to = match (step, place) {
            (Step::Next, Some(place)) => place + 1,
            (Step::Back, Some(place)) => place.checked_sub(1)?,
            (Step::Next, None) => row.first_from(trace, self.time.start),
            (Step::Back, None) => row.first_from(trace, self.time.end).checked_sub(1)?,
            (Step::First, _) => 0,
            (Step::Last, _) => row.len().checked_sub(1)?,
            (Step::Out | Step::In, _) => return None,
        };
        let thing = row.get(to)?;
        self.pick(Some(thing), None);
        self.reveal(thing);
        Some(thing)
    }

    /// Goes from thing to thing in the flame graph. What it comes to, if
    /// there is something.
    pub fn step_below(&mut self, step: Step) -> Option<Thing> {
        let blocks = self.below().flame(self.trace(), self.rows.lanes());
        let thing = {
            let flame = Flame { rows: &self.rows, blocks: &blocks };
            match self.thing.and_then(|thing| Some((flame.place(thing)?, thing))) {
                None => flame.first()?,
                Some((place, thing)) => flame.step(place, thing, step)?,
            }
        };
        self.thing = Some(thing);
        Some(thing)
    }
}

/// The things of a flame graph as the arrow keys go through them.
struct Flame<'a> {
    rows: &'a Rows,
    blocks: &'a [Block],
}

/// A row in one part of a block.
#[derive(Clone, Copy)]
struct Spot {
    block: usize,
    part: usize,
    /// Counted from the top of the block, whose first one is the root's, if
    /// it has one.
    depth: usize,
}

impl Flame<'_> {
    /// The row at `spot`, and the part it is in.
    fn row(&self, spot: Spot) -> Option<(&Row, &Part)> {
        let block = self.blocks.get(spot.block)?;
        let part = block.parts.get(spot.part)?;
        let depth = spot.depth.checked_sub(usize::from(block.root.is_some()))?;
        let nest = self.rows.lanes().nest(part.thread)?;
        Some((nest.rows.get(part.skip + depth)?, part))
    }

    /// The first thing at `spot`, or the last.
    fn end(&self, spot: Spot, last: bool) -> Option<Thing> {
        let (row, part) = self.row(spot)?;
        let within = row.within(self.rows.trace(), &part.time);
        let end = if last { within.clone().next_back() } else { within.clone().next() };
        end.and_then(|at| row.get(at))
    }

    /// What the block `block` begins with.
    fn top(&self, block: usize) -> Option<Thing> {
        let root = self.blocks.get(block)?.root;
        root.or_else(|| self.end(Spot { block, part: 0, depth: 0 }, false))
    }

    /// The first thing, or the last, in the row of `spot`, of the first of
    /// `parts` that has one there.
    fn among(
        &self,
        spot: Spot,
        parts: impl IntoIterator<Item = usize>,
        last: bool,
    ) -> Option<Thing> {
        parts.into_iter().find_map(|part| self.end(Spot { part, ..spot }, last))
    }

    fn first(&self) -> Option<Thing> {
        (0..self.blocks.len()).find_map(|block| self.top(block))
    }

    /// Where `thing` is.
    fn place(&self, thing: Thing) -> Option<Spot> {
        let trace = self.rows.trace();
        let time = trace.time(thing);
        self.blocks.iter().enumerate().find_map(|(at, block)| {
            if block.root == Some(thing) {
                return Some(Spot { block: at, part: 0, depth: 0 });
            }
            let shows = |of: &Part| time.start < of.time.end && time.end > of.time.start;
            let parts = block.parts.iter().enumerate().filter(|(_, part)| shows(part));
            let mut spots = parts.flat_map(|(part, _)| {
                (0..block.depth).map(move |depth| Spot { block: at, part, depth })
            });
            spots.find(|&spot| {
                self.row(spot).is_some_and(|(row, _)| row.position(trace, thing).is_some())
            })
        })
    }

    /// What `step` leads to from `thing`, which is at `spot`.
    fn step(&self, spot: Spot, thing: Thing, step: Step) -> Option<Thing> {
        let trace = self.rows.trace();
        let block = self.blocks.get(spot.block)?;
        let parts = block.parts.len();
        let is_root = block.root == Some(thing);
        match step {
            Step::Out if spot.depth == 0 => self.top(spot.block.checked_sub(1)?),
            Step::Out if spot.depth == 1 && block.root.is_some() => block.root,
            Step::Out => {
                let (row, _) = self.row(Spot { depth: spot.depth - 1, ..spot })?;
                let start = trace.time(thing).start;
                row.top(trace, &(start..start + 1))
            }
            Step::In => {
                let below = Spot { depth: spot.depth + 1, ..spot };
                let inside = if is_root {
                    self.among(below, 0..parts, false)
                } else {
                    let row = self.row(below).map(|(row, _)| row);
                    row.and_then(|row| row.get(row.within(trace, &trace.time(thing)).next()?))
                };
                inside.or_else(|| self.top(spot.block + 1))
            }
            _ if is_root => None,
            Step::First => self.among(spot, 0..parts, false),
            Step::Last => self.among(spot, (0..parts).rev(), true),
            Step::Next | Step::Back => {
                let (row, part) = self.row(spot)?;
                let place = row.position(trace, thing)?;
                let back = step == Step::Back;
                let beside = if back { place.checked_sub(1) } else { Some(place + 1) };
                let beside = beside.filter(|at| row.within(trace, &part.time).contains(at));
                beside.and_then(|at| row.get(at)).or_else(|| {
                    if back {
                        self.among(spot, (0..spot.part).rev(), true)
                    } else {
                        self.among(spot, spot.part + 1..parts, false)
                    }
                })
            }
        }
    }
}

#[cfg(test)]
mod tests;
