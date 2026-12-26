// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a stretch of time comes to, how it is drawn as a flame graph, and
//! what one thing in it was.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::lanes::{Lanes, Nest, Role, What};
use super::rows::Row;
use super::{Doing, Frame, Place, Thing, Time, Timed, To, Trace};

/// What of a trace is looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// A stretch of time, with all that was in it.
    Time(Time),
    /// The frame of this number in [`Trace::frames`], with what led to it.
    Frame(u32),
}

/// How much was in a stretch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    /// The frames of it.
    pub frames: usize,
    /// How many of them were late.
    pub late: usize,
    /// How many pictures of the screen those missed.
    pub missed: u64,
}

/// A stretch of a thread's rows that is a part of a flame graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The number of the thread in [`Trace::threads`].
    pub thread: u32,
    /// Which of its time.
    pub time: Time,
    /// How many of its rows are left out, as the root above says the same.
    pub skip: usize,
}

/// Rows of a flame graph that belong together: those of a thread, or those
/// of all threads that made one frame, one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// What all of it was for, drawn over it: the command that led to a
    /// frame, or the frame itself.
    pub root: Option<Thing>,
    /// What is in it.
    pub parts: Vec<Part>,
    /// How many rows it has, that of the root included.
    pub depth: usize,
}

/// The calls of one name in a stretch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// The text of their name.
    pub name: u32,
    /// How many there were.
    pub count: u64,
    /// How long they took together.
    pub took_ns: u64,
    /// How many bytes they moved together.
    pub amount: u64,
    /// Whether they are there to wait.
    pub waits: bool,
}

/// What one thing was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail<'a> {
    /// The number of the frame it was for in [`Trace::frames`].
    pub frame: Option<u32>,
    /// How long it took.
    pub took_ns: u64,
    /// How much of that its thread was off the processor, for a call.
    pub waited_ns: u64,
    /// The calls in it: what took longest comes first, and what waits last.
    pub calls: Vec<Group>,
    /// How many of them failed.
    pub failed: u64,
    /// The text of the first error of those.
    pub error: u32,
    /// The line of the app's code that it is from.
    pub place: Option<Place<'a>>,
    /// The number of its thread in [`Trace::threads`].
    pub thread: Option<u32>,
}

impl Chosen {
    /// When it was.
    #[must_use]
    pub fn time(&self, trace: &Trace) -> Time {
        match self {
            Chosen::Time(time) => time.clone(),
            Chosen::Frame(at) => trace.time(Thing::Frame(*at)),
        }
    }

    /// How much was in it.
    #[must_use]
    pub fn sum(&self, trace: &Trace) -> Sum {
        let mut sum = Sum::default();
        let add = |frame: &Frame| {
            sum.frames += 1;
            sum.late += usize::from(frame.missed > 0);
            sum.missed += u64::from(frame.missed);
        };
        match self {
            Chosen::Frame(at) => trace.frames.get(*at as usize).into_iter().for_each(add),
            Chosen::Time(_) => {
                let lanes = trace.lanes();
                let frames = lanes.lanes.iter().find(|lane| lane.what == What::Frames);
                let row = frames.and_then(|frames| lanes.row(frames));
                let things = row.into_iter().flat_map(|row| self.things(trace, row));
                things.filter_map(|thing| trace.frame(thing)).for_each(add);
            }
        }
        sum
    }

    /// What was done in it of `row`: what began in it, after what was going
    /// on when it began.
    pub fn things<'a>(
        &self,
        trace: &'a Trace,
        row: &'a Row,
    ) -> impl Iterator<Item = Thing> + use<'a> {
        let began = row.within(trace, &self.time(trace));
        self.going_on(trace, row).chain(began).filter_map(|at| row.get(at))
    }

    /// How many [`Chosen::things`] there are, found without going through
    /// them.
    #[must_use]
    pub fn count(&self, trace: &Trace, row: &Row) -> usize {
        self.going_on(trace, row).count() + row.within(trace, &self.time(trace)).len()
    }

    /// The places in `row` of what a stretch found going on. A frame has
    /// only what began for it.
    fn going_on<'a>(
        &self,
        trace: &'a Trace,
        row: &'a Row,
    ) -> impl Iterator<Item = usize> + use<'a> {
        let time = match self {
            Chosen::Time(time) => Some(time.start),
            Chosen::Frame(_) => None,
        };
        time.into_iter().flat_map(|time| row.going_on(trace, time))
    }

    /// Its flame graph: a block for each thread that did something, or one
    /// alone for a frame. `lanes` are all that `trace` has, or what a filter
    /// left of them.
    #[must_use]
    pub fn flame(&self, trace: &Trace, lanes: &Lanes) -> Vec<Block> {
        let depth = |part: &Part| {
            let rows = lanes.nest(part.thread).map_or(&[][..], |nest| &nest.rows);
            let last = rows.iter().rposition(|row| row.top(trace, &part.time).is_some());
            last.map_or(0, |last| (last + 1).saturating_sub(part.skip))
        };
        match self {
            Chosen::Time(time) => lanes
                .nests
                .iter()
                .map(|nest| Part { thread: nest.thread, time: time.clone(), skip: 0 })
                .map(|part| Block { root: None, depth: depth(&part), parts: vec![part] })
                .filter(|block| block.depth > 0)
                .collect(),
            Chosen::Frame(at) => {
                let Some((root, parts)) = frame_parts(trace, *at) else { return Vec::new() };
                let depth = 1 + parts.iter().map(depth).max().unwrap_or(0);
                vec![Block { root: Some(root), parts, depth }]
            }
        }
    }
}

/// What a frame was for and what was done for it: the command that led to
/// it, or the frame itself, and the parts of the threads that made it.
fn frame_parts(trace: &Trace, at: u32) -> Option<(Thing, Vec<Part>)> {
    let frame = trace.frames.get(at as usize)?;
    let process = |thread: u32| trace.threads.get(thread as usize).map(|thread| thread.process);
    let lanes = trace.lanes();
    let own =
        |nest: &&Nest| nest.role == Role::Windows && process(nest.thread) == process(frame.thread);
    let mut parts = Vec::new();
    let mut root = Thing::Frame(at);
    let drawing = trace.spans_from(&(frame.built_ns..frame.time().end));
    let drawing = drawing.map(|at| &trace.spans[at]).find(|span| {
        span.doing == Doing::Draw && span.frame == frame.number && span.thread == frame.thread
    });
    if let Some(nest) = lanes.nests.iter().find(own) {
        let part = |time: Time, skip| Part { thread: nest.thread, time, skip };
        // The turns are not shown: they are what the frame is anyway.
        let mut from = frame.start_ns;
        if let Some((command, time)) = longest_command(trace, nest.thread, frame) {
            root = Thing::Span(command);
            let row = nest.rows.iter().position(|row| row.position(trace, root).is_some());
            parts.push(part(from..time.start, 1));
            parts.push(part(time.clone(), row.map_or(2, |row| row + 1)));
            from = time.end;
        }
        parts.push(part(from..frame.built_ns.max(from), 1));
        let built = drawing.map_or(frame.time().end, |span| span.start_ns);
        parts.push(part(frame.built_ns.max(from)..built, 0));
    }
    if let Some(span) = drawing {
        parts.push(Part { thread: frame.thread, time: span.time(), skip: 0 });
    }
    parts.retain(|part| part.time.start < part.time.end);
    Some((root, parts))
}

/// The command on `thread` that took longest of those that led to `frame`.
fn longest_command(trace: &Trace, thread: u32, frame: &super::Frame) -> Option<(u32, Time)> {
    trace
        .spans_from(&(frame.start_ns..frame.built_ns))
        .map(|at| (at as u32, &trace.spans[at]))
        .filter(|(_, span)| span.doing == Doing::Command && span.thread == thread)
        .max_by_key(|(at, span)| (span.took_ns, Reverse(*at)))
        .map(|(at, span)| (at, span.time()))
}

impl Trace {
    /// The numbers of the calls that began in `time`.
    #[must_use]
    pub fn calls_from(&self, time: &Time) -> std::ops::Range<usize> {
        let from = |start: u64| self.calls.partition_point(|call| call.start_ns < start);
        from(time.start)..from(time.end.max(time.start))
    }

    /// The numbers of the spans that began in `time`.
    #[must_use]
    pub fn spans_from(&self, time: &Time) -> std::ops::Range<usize> {
        let from = |start: u64| self.spans.partition_point(|span| span.start_ns < start);
        from(time.start)..from(time.end.max(time.start))
    }

    /// The command that `thing`, a turn or a frame, was for: the one that
    /// took longest.
    #[must_use]
    pub fn command_of(&self, thing: Thing) -> Option<Thing> {
        match thing {
            Thing::Frame(at) => {
                frame_parts(self, at).map(|(root, _)| root).filter(|root| *root != thing)
            }
            Thing::Span(_) => {
                let turn = self.span(thing).filter(|span| span.doing == Doing::Turn)?;
                let time = turn.time();
                let spans = self.spans_from(&time).map(|at| (at as u32, &self.spans[at]));
                spans
                    .filter(|(_, span)| span.doing == Doing::Command && span.thread == turn.thread)
                    .max_by_key(|(at, span)| (span.took_ns, Reverse(*at)))
                    .map(|(at, _)| Thing::Span(at))
            }
            Thing::Call(_) | Thing::Wait(_) => None,
        }
    }

    /// What took longest of what was done for the frame `at` below its
    /// root: why it was late, if it was.
    #[must_use]
    pub fn cause(&self, at: u32) -> Option<Thing> {
        let (_, parts) = frame_parts(self, at)?;
        let things = parts.iter().filter_map(|part| {
            let row = self.lanes().nest(part.thread)?.rows.get(part.skip)?;
            Some(row.within(self, &part.time).filter_map(|at| row.get(at)))
        });
        let took = |thing: &Thing| {
            let time = self.time(*thing);
            time.end - time.start
        };
        things.flatten().max_by_key(took)
    }

    /// The numbers of the calls that `thing` made: those on its thread in
    /// its time, or those of all that was done for a frame.
    pub fn calls_of(&self, thing: Thing) -> impl Iterator<Item = u32> + '_ {
        let parts = match thing {
            Thing::Call(_) | Thing::Wait(_) => Vec::new(),
            Thing::Span(_) => self
                .thread_of(thing)
                .map(|thread| Part { thread, time: self.time(thing), skip: 0 })
                .into_iter()
                .collect(),
            Thing::Frame(at) => frame_parts(self, at).map_or_else(Vec::new, |(_, parts)| parts),
        };
        let own = match thing {
            Thing::Call(at) | Thing::Wait(at) => Some(at),
            Thing::Span(_) | Thing::Frame(_) => None,
        };
        let in_parts = parts.into_iter().flat_map(move |part| {
            let calls = self.calls_from(&part.time);
            calls.filter(move |&at| self.calls[at].thread == part.thread).map(|at| at as u32)
        });
        own.into_iter().chain(in_parts)
    }

    /// The frame that `thing` was done for: the one in whose time it began,
    /// if its thread makes frames.
    #[must_use]
    pub fn frame_of(&self, thing: Thing) -> Option<u32> {
        if let Thing::Frame(at) = thing {
            return Some(at);
        }
        let thread = self.thread_of(thing)?;
        let nest = self.lanes().nest(thread).filter(|nest| nest.role != Role::Other)?;
        let time = self.time(thing);
        let after = self.frames.partition_point(|frame| frame.start_ns <= time.start);
        // Frames overlap where one is drawn while the next is built.
        let near = (after.saturating_sub(FRAMES_NEAR)..after).rev();
        near.map(|at| at as u32).find(|&at| {
            let parts = frame_parts(self, at).map_or_else(Vec::new, |(_, parts)| parts);
            parts.iter().any(|part| part.thread == nest.thread && part.time.contains(&time.start))
        })
    }

    /// What `thing` was.
    #[must_use]
    pub fn detail(&self, thing: Thing) -> Detail<'_> {
        let mut groups: HashMap<u32, Group> = HashMap::new();
        let (mut failed, mut error) = (0, 0);
        for at in self.calls_of(thing) {
            let call = &self.calls[at as usize];
            if call.error != 0 {
                failed += 1;
                error = if error == 0 { call.error } else { error };
            }
            let new = Group { name: call.name, waits: call.to == To::Wait, ..Group::default() };
            let group = groups.entry(call.name).or_insert(new);
            group.count += 1;
            group.took_ns = group.took_ns.saturating_add(call.took_ns);
            group.amount = group.amount.saturating_add(call.amount);
        }
        let mut groups: Vec<Group> = groups.into_values().collect();
        groups.sort_unstable_by_key(|group| (group.waits, Reverse(group.took_ns), group.name));
        let time = self.time(thing);
        let of_span = self.span(thing).filter(|span| span.line > 0);
        let of_span = of_span.map(|span| Place { file: self.text(span.file), line: span.line });
        let of_call = || self.origin(self.call(thing)?.stack);
        Detail {
            frame: self.frame_of(thing),
            took_ns: time.end - time.start,
            waited_ns: self.call(thing).map_or(0, |call| call.waited_ns),
            calls: groups,
            failed,
            error,
            place: of_span.or_else(of_call),
            thread: self.thread_of(thing),
        }
    }

    /// The things that `thing` lay in on its thread, outermost first.
    #[must_use]
    pub fn around(&self, thing: Thing) -> Vec<Thing> {
        let nest = self.thread_of(thing).and_then(|thread| self.lanes().nest(thread));
        let rows = nest.map_or(&[][..], |nest| &nest.rows);
        let time = self.time(thing);
        rows.iter()
            .take_while(|row| row.position(self, thing).is_none())
            .filter_map(|row| row.top(self, &(time.start..time.start + 1)))
            .collect()
    }
}

/// How many frames can be under way at once: one that is built, one that is
/// drawn, and those that wait for the desktop.
const FRAMES_NEAR: usize = 8;

#[cfg(test)]
mod tests;
