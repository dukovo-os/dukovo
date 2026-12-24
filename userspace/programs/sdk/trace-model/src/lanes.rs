// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which rows a trace has: the lanes over all of its time, and for each
//! thread what lay within what.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::late::LateTimes;
use super::rows::{Packed, Row};
use super::{Doing, Thing, Timed, To, Trace};

/// How deep things are shown within others: far more than views and calls
/// go. What lies deeper shares the last row.
pub const DEPTH_MOST: usize = 64;

/// How many names a lane is explained with at most.
pub const NAMES_MOST: usize = 3;

/// What a lane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// The commands that a person gave.
    Commands,
    /// The frames of all windows.
    Frames,
    /// What the thread of this number in [`Trace::threads`] did.
    Thread(u32),
    /// The calls that went to files.
    Files,
    /// The calls that went to services.
    Services,
    /// The calls that went to other computers.
    Network,
}

/// What a thread is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// It runs the commands and builds the windows.
    Windows,
    /// It draws them.
    Drawing,
    /// Something of the app's own.
    Other,
}

/// What a thread did, as rows: what lay within another thing is one row
/// further down.
#[derive(Debug)]
pub struct Nest {
    /// The number of the thread in [`Trace::threads`].
    pub thread: u32,
    /// What it is for.
    pub role: Role,
    /// Its rows.
    pub rows: Vec<Row>,
}

/// A row over all of the time.
#[derive(Debug)]
pub struct Lane {
    /// What it shows.
    pub what: What,
    /// Its own row; none for a thread, whose first one it is.
    row: Option<Row>,
    /// The texts that say more of it, the most frequent first: the methods
    /// of the calls to files, the services, the other computers.
    pub names: Vec<u32>,
}

/// The rows of a trace.
#[derive(Debug, Default)]
pub struct Lanes {
    /// Those over all of the time, in the order they are shown in. One with
    /// nothing in it is left out.
    pub lanes: Vec<Lane>,
    /// What each thread did, in the order of [`Role`] and then as they came.
    pub nests: Vec<Nest>,
    /// Everything, as a table has it: spans, calls and frames by their
    /// beginning.
    pub all: Row,
}

/// Which things of a trace are looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Only what has these letters in its name or in what it went to.
    pub search: String,
    /// Only calls of this name; all for 0.
    pub only: u32,
    /// No calls of these names.
    pub without: Vec<u32>,
    /// Only what was in the time of a late frame.
    pub late: bool,
}

/// Puts the things of one thread in rows.
#[derive(Default)]
struct Nesting {
    /// The ends of what the next thing may lie in.
    open: Vec<u64>,
    rows: Vec<Vec<Packed>>,
    role: Option<Role>,
}

impl Nesting {
    fn put(&mut self, thing: Thing, start: u64, end: u64) -> usize {
        while self.open.last().is_some_and(|&last| last <= start) {
            self.open.pop();
        }
        let depth = self.open.len();
        if depth < DEPTH_MOST {
            self.open.push(end);
        }
        self.put_at(depth, thing);
        depth
    }

    fn put_at(&mut self, depth: usize, thing: Thing) {
        let depth = depth.min(DEPTH_MOST - 1);
        if self.rows.len() <= depth {
            self.rows.resize_with(depth + 1, Vec::new);
        }
        self.rows[depth].push(thing.into());
    }
}

impl Lanes {
    /// The rows of `trace`, whose things are in order.
    pub(crate) fn of(trace: &Trace) -> Lanes {
        let mut threads: Vec<Nesting> = Vec::new();
        threads.resize_with(trace.threads.len(), Nesting::default);
        let mut all = Vec::with_capacity(trace.calls.len() + trace.spans.len());
        let (mut files, mut services, mut network) = (Vec::new(), Vec::new(), Vec::new());
        let mut commands = Vec::new();
        let (mut calls, mut spans) = (trace.calls.iter().zip(0..), trace.spans.iter().zip(0..));
        let mut frames = trace.frames.iter().zip(0..).peekable();
        let (mut call, mut span) = (calls.next(), spans.next());
        loop {
            // A span is the outer one of two that began together.
            let start = match (call, span) {
                (Some((a, _)), Some((b, _))) => a.start_ns.min(b.start_ns),
                (Some((a, _)), None) => a.start_ns,
                (None, Some((b, _))) => b.start_ns,
                (None, None) => break,
            };
            while let Some((_, at)) = frames.next_if(|(frame, _)| frame.start_ns <= start) {
                all.push(Thing::Frame(at).into());
            }
            if let Some((of, at)) = span.filter(|(of, _)| of.start_ns == start) {
                span = spans.next();
                let thing = Thing::Span(at);
                all.push(thing.into());
                if of.doing == Doing::Command && of.by_person {
                    commands.push(thing.into());
                }
                if let Some(thread) = threads.get_mut(of.thread as usize) {
                    thread.put(thing, of.start_ns, of.time().end);
                    let role = match of.doing {
                        Doing::Own => None,
                        Doing::Draw => Some(Role::Drawing),
                        _ => Some(Role::Windows),
                    };
                    thread.role = thread.role.into_iter().chain(role).min();
                }
            } else if let Some((of, at)) = call {
                call = calls.next();
                let thing = Thing::Call(at);
                all.push(thing.into());
                match of.to {
                    To::File => files.push(thing.into()),
                    To::Service => services.push(thing.into()),
                    To::Network => network.push(thing.into()),
                    To::System | To::Desktop | To::Wait => {}
                }
                if let Some(thread) = threads.get_mut(of.thread as usize) {
                    let depth = thread.put(thing, of.start_ns, of.time().end);
                    // A call that is there to wait is a wait itself.
                    if of.waited_ns > 0 && of.to != To::Wait {
                        thread.put_at(depth + 1, Thing::Wait(at));
                    }
                }
            }
        }
        all.extend(frames.map(|(_, at)| Packed::from(Thing::Frame(at))));

        let mut nests: Vec<Nest> = threads
            .into_iter()
            .zip(0..)
            .filter(|(nesting, _)| !nesting.rows.is_empty())
            .map(|(nesting, thread)| Nest {
                thread,
                role: nesting.role.unwrap_or(Role::Other),
                rows: nesting.rows.into_iter().map(|row| Row::of(row, trace)).collect(),
            })
            .collect();
        nests.sort_by_key(|nest| nest.role);

        let of_frames = (0..trace.frames.len() as u32).map(|at| Thing::Frame(at).into());
        let of_frames = Row::of(of_frames.collect(), trace);
        let own = |what, row: Row, names| Lane { what, row: Some(row), names };
        let thread =
            |nest: &Nest| Lane { what: What::Thread(nest.thread), row: None, names: Vec::new() };
        let subject = |thing| trace.call(thing).map_or(0, |call| call.subject);
        let method = |thing| trace.call(thing).map_or(0, |call| call.name);
        let (files, services, network) =
            (Row::of(files, trace), Row::of(services, trace), Row::of(network, trace));
        let mut lanes = vec![
            own(What::Commands, Row::of(commands, trace), Vec::new()),
            own(What::Frames, of_frames, Vec::new()),
        ];
        lanes.extend(nests.iter().filter(|nest| nest.role != Role::Other).map(thread));
        let names = [most_often(&files, method), most_often(&services, subject)];
        let hosts = most_often(&network, subject);
        let [methods, served] = names;
        lanes.push(own(What::Files, files, methods));
        lanes.push(own(What::Services, services, served));
        lanes.push(own(What::Network, network, hosts));
        lanes.extend(nests.iter().filter(|nest| nest.role == Role::Other).map(thread));
        lanes.retain(|lane| lane.row.as_ref().is_none_or(|row| !row.is_empty()));
        Lanes { lanes, nests, all: Row::of(all, trace) }
    }

    /// The same lanes with only what `filter` lets through.
    #[must_use]
    pub fn filtered(&self, trace: &Trace, filter: &Filter) -> Lanes {
        let filter = Sieve::of(trace, filter);
        let keep = |thing| filter.keeps(trace, thing);
        let kept = |row: &Row| row.filtered(trace, keep);
        Lanes {
            lanes: self
                .lanes
                .iter()
                .map(|lane| Lane {
                    what: lane.what,
                    row: lane.row.as_ref().map(kept),
                    names: lane.names.clone(),
                })
                .collect(),
            nests: self
                .nests
                .iter()
                .map(|nest| Nest { rows: nest.rows.iter().map(kept).collect(), ..*nest })
                .collect(),
            all: kept(&self.all),
        }
    }

    /// The row of `lane`, one of [`Lanes::lanes`].
    #[must_use]
    pub fn row<'a>(&'a self, lane: &'a Lane) -> Option<&'a Row> {
        match lane.what {
            What::Thread(thread) => self.nest(thread)?.rows.first(),
            _ => lane.row.as_ref(),
        }
    }

    /// What the thread `thread` did, if anything.
    #[must_use]
    pub fn nest(&self, thread: u32) -> Option<&Nest> {
        self.nests.iter().find(|nest| nest.thread == thread)
    }
}

/// The names that the things of `row` have most often, at most
/// [`NAMES_MOST`], in the order in which each came first.
fn most_often(row: &Row, name: impl Fn(Thing) -> u32) -> Vec<u32> {
    let mut counts: HashMap<u32, (usize, usize)> = HashMap::new();
    for (at, thing) in row.iter().enumerate() {
        counts.entry(name(thing)).or_insert((0, at)).0 += 1;
    }
    counts.remove(&0);
    let mut names: Vec<(u32, (usize, usize))> = counts.into_iter().collect();
    names.sort_unstable_by_key(|&(_, (count, first))| (Reverse(count), first));
    names.truncate(NAMES_MOST);
    names.sort_unstable_by_key(|&(_, (_, first))| first);
    names.into_iter().map(|(name, _)| name).collect()
}

/// A [`Filter`] for one trace: what it asks of a thing is one look.
struct Sieve<'a> {
    filter: &'a Filter,
    /// Whether the text of each number has the letters, from 1 on; none to
    /// let all through.
    found: Option<Vec<bool>>,
    late: Option<LateTimes>,
}

impl<'a> Sieve<'a> {
    fn of(trace: &Trace, filter: &'a Filter) -> Sieve<'a> {
        let search = filter.search.trim().to_lowercase();
        let found = (!search.is_empty()).then(|| {
            trace.texts.iter().map(|text| text.to_lowercase().contains(&search)).collect()
        });
        Sieve { filter, found, late: filter.late.then(|| LateTimes::of(trace)) }
    }

    fn has(&self, texts: [u32; 2]) -> bool {
        let Some(found) = &self.found else { return true };
        let at = texts.map(|text| (text as usize).checked_sub(1));
        at.into_iter().flatten().any(|at| found.get(at) == Some(&true))
    }

    fn keeps(&self, trace: &Trace, thing: Thing) -> bool {
        let time = trace.time(thing);
        if self.late.as_ref().is_some_and(|late| !late.meets(&time)) {
            return false;
        }
        match thing {
            Thing::Call(_) | Thing::Wait(_) => trace.call(thing).is_some_and(|call| {
                let Filter { only, without, .. } = self.filter;
                (*only == 0 || *only == call.name)
                    && !without.contains(&call.name)
                    && self.has([call.name, call.subject])
            }),
            // A layout or a picture has no name that anybody would look
            // for, and frames show where in time the rest is.
            Thing::Span(_) => trace.span(thing).is_some_and(|span| self.has([span.name, 0])),
            Thing::Frame(at) => {
                self.late.is_none()
                    || trace.frames.get(at as usize).is_some_and(|frame| frame.missed > 0)
            }
        }
    }
}

#[cfg(test)]
mod tests;
