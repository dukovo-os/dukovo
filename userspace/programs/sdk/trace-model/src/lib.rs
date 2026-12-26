// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a trace of an app says (ADR 1249): the model that `dukovo trace` sums
//! up in a terminal and its window shows. There is no widget in it, and no
//! word that a person reads but the names in the trace itself.
//!
//! [`Loader`] takes the bytes of a trace as they come and gives a [`Trace`].
//! A trace may be anybody's file, so nothing in it is trusted: `dkv::trace`
//! checks each part, a number that names nothing stands for nothing
//! ([`Trace::text`]), and each kind of thing is kept up to a bound, with what
//! came after it counted as missing.
//!
//! An hour of an app's life is millions of calls. They are kept in the order
//! of their beginning, small ([`Call`]), and what is asked of them is found
//! by halving, never by going through all of them: [`rows::Row`] gives the
//! bars that a picture of any stretch of time has room for in the time it
//! takes to draw them.
//!
//! - [`lanes`]: which rows there are, and what lay within what.
//! - [`chosen`]: what a stretch of time, or one thing in it, comes to.
//! - [`costs`]: which calls of the whole trace took the most.
//! - [`advice`]: what of it a developer can do better.
//! - [`chrome`]: the same trace for Perfetto.
//! - [`window`]: what `dukovo` and the window say to each other.
#![forbid(unsafe_code)]

pub mod advice;
pub mod chosen;
pub mod chrome;
pub mod costs;
pub mod lanes;
mod late;
mod load;
pub mod rows;
#[cfg(any(test, feature = "sample"))]
pub mod sample;
#[cfg(test)]
mod tests;
pub mod window;

use std::collections::HashMap;
use std::ops::Range;

pub use dkv::trace::{About, Began, Doing, Ended, Lost, Malformed, To};

pub use self::load::{Loader, begin, read};

/// The most calls that are kept: an hour of an app that makes two thousand a
/// second. They take half a gigabyte.
pub const CALLS_MOST: usize = 8 << 20;

/// The most spans that are kept: many times what the frames of an hour have.
pub const SPANS_MOST: usize = 4 << 20;

/// The most frames that are kept: those of several windows in an hour.
pub const FRAMES_MOST: usize = 1 << 20;

/// The most texts, stacks and places in the code that are kept of each.
pub const NAMED_MOST: usize = 1 << 20;

/// The most threads and processes that are kept of each.
pub const THREADS_MOST: usize = 1 << 12;

/// The most stretches with losses that are kept.
pub const LOSSES_MOST: usize = 1 << 16;

/// The most bytes that are kept of the data of reads and writes.
pub const DATA_MOST: usize = 256 << 20;

/// A stretch of time in nanoseconds since the trace began.
pub type Time = Range<u64>;

/// A call of the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Call {
    /// When it began.
    pub start_ns: u64,
    /// How long it took.
    pub took_ns: u64,
    /// How much of that its thread was off the processor.
    pub waited_ns: u64,
    /// How many bytes it moved.
    pub amount: u64,
    /// The number of its thread in [`Trace::threads`].
    pub thread: u32,
    /// The text of its name: `file.read`.
    pub name: u32,
    /// The text of what it went to, 0 if unknown.
    pub subject: u32,
    /// The text of its error, 0 if it went well.
    pub error: u32,
    /// The stack it was made from, 0 if unknown.
    pub stack: u32,
    /// What it went to.
    pub to: To,
}

/// A stretch of what the app says it did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// When it began.
    pub start_ns: u64,
    /// How long it took.
    pub took_ns: u64,
    /// The number of the frame it was for, 0 if for none.
    pub frame: u64,
    /// The number of its thread in [`Trace::threads`].
    pub thread: u32,
    /// The text of its name, 0 if it has none.
    pub name: u32,
    /// The text of the path of its file, 0 if unknown.
    pub file: u32,
    /// The line in that.
    pub line: u32,
    /// What it was.
    pub doing: Doing,
    /// Whether a person asked for it.
    pub by_person: bool,
}

/// A frame of a window's.
///
/// An app knows as it begins to build a window when the picture will be on
/// the screen: that is when the frame is due. What it did before, such as a
/// command that a click ran, is not in that, though the person waits for it
/// just the same. So a frame here begins with the turns that led to it, and
/// each whole picture of the screen that went by in those is missed as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// When the first turn that led to it began, or its building where none
    /// did.
    pub start_ns: u64,
    /// How long it took from then until the desktop had it.
    pub took_ns: u64,
    /// When its building began.
    pub built_ns: u64,
    /// Its number.
    pub number: u64,
    /// When it was due on the screen; 0 if unknown.
    pub due_ns: u64,
    /// When it was on the screen; 0 for one that never was.
    pub shown_ns: u64,
    /// How long the screen shows one picture; 0 if unknown.
    pub refresh_ns: u64,
    /// The number of the thread that drew it in [`Trace::threads`].
    pub thread: u32,
    /// How many pictures of the screen went by without it: a late frame has
    /// some.
    pub missed: u32,
}

/// One thing in a trace, by its number among those of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    /// Of [`Trace::calls`].
    Call(u32),
    /// Of [`Trace::spans`].
    Span(u32),
    /// Of [`Trace::frames`].
    Frame(u32),
    /// What the call of this number waited.
    Wait(u32),
}

/// Something that has a beginning and an end.
pub trait Timed {
    /// When it was.
    fn time(&self) -> Time;
}

macro_rules! timed {
    ($($of:ty),*) => {$(
        impl Timed for $of {
            fn time(&self) -> Time {
                self.start_ns..self.start_ns.saturating_add(self.took_ns)
            }
        }
    )*};
}
timed!(Call, Span, Frame);

/// A process of the app's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Process {
    /// Its number on the computer it ran on.
    pub number: u64,
    /// The number of the one that started it; 0 for the app itself.
    pub parent: u64,
    /// The text of its program's name.
    pub name: u32,
}

/// A thread of the app's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thread {
    /// Its number on the computer it ran on.
    pub number: u64,
    /// The number of its process there.
    pub process: u64,
    /// The text of its name, 0 if it has none.
    pub name: u32,
}

/// Something is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loss {
    /// When that was heard.
    pub time_ns: u64,
    /// What.
    pub what: Lost,
    /// How many, at least.
    pub count: u64,
}

/// A line of the app's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place<'a> {
    /// The path of its file, below the app's folder.
    pub file: &'a str,
    /// The line, counted from 1.
    pub line: u32,
}

/// The data of a read or a write: what the app gave, and what it got.
type Data = (Box<[u8]>, Box<[u8]>);

/// A trace.
#[derive(Debug, Default)]
pub struct Trace {
    /// What it is of.
    pub about: About,
    /// How it began.
    pub began: Began,
    /// How the app ended; none for a trace that was cut off.
    pub ended: Option<Ended>,
    texts: Vec<Box<str>>,
    stacks: Vec<Box<[u64]>>,
    /// The innermost place of each stack: the text of its file, and the
    /// line. A line of 0 is none.
    origins: Vec<(u32, u32)>,
    /// The lines at an address of a stack, innermost first: a function that
    /// was put into others has one for each.
    places: HashMap<u64, Vec<(u32, u32)>>,
    /// The processes, in the order they came.
    pub processes: Vec<Process>,
    /// The threads, in the order they came.
    pub threads: Vec<Thread>,
    /// The calls by when they began.
    pub calls: Vec<Call>,
    /// The spans by when they began.
    pub spans: Vec<Span>,
    /// The frames by when they began.
    pub frames: Vec<Frame>,
    /// What is missing, in order.
    pub losses: Vec<Loss>,
    /// By the call.
    data: HashMap<u32, Data>,
    /// The end of the last thing in it.
    pub end_ns: u64,
    /// How long the screen showed each picture, by what most frames say.
    pub refresh_ns: u64,
    lanes: lanes::Lanes,
}

impl Trace {
    /// The text of the number `number`; an empty one for 0 and for a number
    /// that names none.
    #[must_use]
    pub fn text(&self, number: u32) -> &str {
        let at = (number as usize).checked_sub(1);
        at.and_then(|at| self.texts.get(at)).map_or("", |text| text)
    }

    /// How long the app ran, from the first moment of the trace: to its end,
    /// or to the last thing in a trace that lacks it.
    #[must_use]
    pub fn ran_ns(&self) -> u64 {
        self.ended.map_or(self.end_ns, |ended| ended.time_ns)
    }

    /// Whether nothing was traced: the app ended before it did anything
    /// that a trace shows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty() && self.spans.is_empty() && self.frames.is_empty()
    }

    /// All of its time.
    #[must_use]
    pub fn whole(&self) -> Time {
        0..self.end_ns.max(1)
    }

    /// The lines of the app's code that the stack `stack` leads through,
    /// innermost first.
    pub fn places(&self, stack: u32) -> impl Iterator<Item = Place<'_>> {
        let at = (stack as usize).checked_sub(1);
        let frames = at.and_then(|at| self.stacks.get(at)).map_or(&[][..], |frames| frames);
        frames
            .iter()
            .filter_map(|address| self.places.get(address))
            .flatten()
            .map(|&(file, line)| Place { file: self.text(file), line })
    }

    /// The innermost line of the app's code on the stack `stack`: where it
    /// made the call.
    #[must_use]
    pub fn origin(&self, stack: u32) -> Option<Place<'_>> {
        let at = (stack as usize).checked_sub(1)?;
        let &(file, line) = self.origins.get(at)?;
        (line > 0).then(|| Place { file: self.text(file), line })
    }

    /// The addresses of the program in all stacks, each once, for whoever
    /// has the program to look their lines up.
    #[must_use]
    pub fn addresses(&self) -> Vec<u64> {
        let mut addresses: Vec<u64> =
            self.stacks.iter().flat_map(|frames| frames.iter().copied()).collect();
        addresses.sort_unstable();
        addresses.dedup();
        addresses
    }

    /// The data that call `call` moved, if the trace has it: what the app
    /// gave, and what it got.
    #[must_use]
    pub fn data(&self, call: u32) -> Option<(&[u8], &[u8])> {
        self.data.get(&call).map(|(input, output)| (&**input, &**output))
    }

    /// When `thing` was; no time at the beginning for one that is not in it.
    #[must_use]
    pub fn time(&self, thing: Thing) -> Time {
        match thing {
            Thing::Call(at) => self.calls.get(at as usize).map(Timed::time),
            Thing::Span(at) => self.spans.get(at as usize).map(Timed::time),
            Thing::Frame(at) => self.frames.get(at as usize).map(Timed::time),
            // Where in the call the waits were is not known.
            Thing::Wait(at) => self.calls.get(at as usize).map(|call| {
                call.start_ns..call.start_ns.saturating_add(call.waited_ns.min(call.took_ns))
            }),
        }
        .unwrap_or_default()
    }

    /// The call that `thing` is, or whose wait it is.
    #[must_use]
    pub fn call(&self, thing: Thing) -> Option<&Call> {
        match thing {
            Thing::Call(at) | Thing::Wait(at) => self.calls.get(at as usize),
            Thing::Span(_) | Thing::Frame(_) => None,
        }
    }

    /// The span that `thing` is.
    #[must_use]
    pub fn span(&self, thing: Thing) -> Option<&Span> {
        match thing {
            Thing::Span(at) => self.spans.get(at as usize),
            _ => None,
        }
    }

    /// The frame that `thing` is.
    #[must_use]
    pub fn frame(&self, thing: Thing) -> Option<&Frame> {
        match thing {
            Thing::Frame(at) => self.frames.get(at as usize),
            _ => None,
        }
    }

    /// The number of the thread that `thing` was on in [`Trace::threads`].
    #[must_use]
    pub fn thread_of(&self, thing: Thing) -> Option<u32> {
        let of_call = self.call(thing).map(|call| call.thread);
        let of_span = self.span(thing).map(|span| span.thread);
        of_call.or(of_span).or_else(|| self.frame(thing).map(|frame| frame.thread))
    }

    /// How many of `what` are missing in all of it.
    #[must_use]
    pub fn lost(&self, what: Lost) -> u64 {
        let of_it = self.losses.iter().filter(|loss| loss.what == what);
        of_it.fold(0, |sum, loss| sum.saturating_add(loss.count))
    }

    /// The name of thread `thread` of [`Trace::threads`]: its own, or that of
    /// its process for one that has none; and whether it is the first of its
    /// process.
    #[must_use]
    pub fn thread_name(&self, thread: u32) -> (&str, bool) {
        let Some(thread) = self.threads.get(thread as usize) else { return ("", false) };
        let is_first = thread.number == thread.process;
        let own = self.text(thread.name);
        if !own.is_empty() {
            return (own, is_first);
        }
        let process = self.processes.iter().find(|process| process.number == thread.process);
        (process.map_or("", |process| self.text(process.name)), is_first)
    }

    /// Which rows it has.
    #[must_use]
    pub fn lanes(&self) -> &lanes::Lanes {
        &self.lanes
    }
}
