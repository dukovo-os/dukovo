// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a traced run of an app under development says of it (ADR 1249):
//! each call it made of the system, what the app said it was doing
//! meanwhile, and each frame it showed. `bundle develop --trace` writes it
//! between its news ([`crate::develop::Told`]), and `dukovo` on the
//! developer's computer reads it, joins it with the lines of the app's code
//! and keeps it as a file.
//!
//! A trace is a row of [`Part`]s. What comes again and again is said once
//! and then named by its number: each [`Part::Text`] and each
//! [`Part::Stack`] has the next number of its kind, from 1 on, and 0 stands
//! for none. Times are nanoseconds since the trace began.
//!
//! On the way and in a file each part is its kind (a byte), its length and
//! its fields. Numbers have as few bytes as they need, seven bits in each,
//! the lowest first (LEB128), and a time is said as the way from the one
//! before it, so a call takes some twenty bytes. A reader passes over a
//! kind it does not know and what follows the fields it knows: a later
//! version adds both without a new format. A file starts with [`HEAD`].
//!
//! Nothing here has the data of a read or a write unless its developer
//! asked for it ([`Part::Data`]): the runner leaves it out before the trace
//! leaves the computer the app runs on. Paths, addresses and names stay, as
//! a trace without them says nothing.
//!
//! What is read may be anybody's: a file from a stranger, or what an app
//! says of itself. Every length is checked before it is used, no part is
//! longer than [`PART_MOST`], and a number that names nothing is the
//! reader's to find ([`Part`] is what was said, not what is true).

mod read;
mod write;

use serde::{Deserialize, Serialize};

pub use read::{Malformed, Reader};
pub use write::Writer;

/// What the file of a trace starts with, in place of a magic number that
/// nobody can read. The number is the format's version.
pub const HEAD: &[u8] = b"dukovo trace 1\n";

/// What the name of the file of a trace ends in.
pub const EXTENSION: &str = "dktrace";

/// The longest part: with room for the data of a call, and for what a
/// trace says about itself.
pub const PART_MOST: usize = 64 << 10;

/// The longest text, in bytes: a path or a name that is longer is cut. The
/// kernel's trace has 256 bytes of a path.
pub const TEXT_MOST: usize = 1024;

/// The most return addresses a stack has: more than there are between a
/// call and the function of the app's own that it is about.
pub const STACK_MOST: usize = 64;

/// What a trace is of: the JSON of [`Part::About`]. A field that is not
/// there is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// The app's name, as people read it.
    pub name: String,
    /// Its ID, as it has it while it runs from its folder.
    pub id: String,
    /// Its version.
    pub version: String,
    /// The system it ran on: `Dukovo 1.0.0`.
    pub system: String,
}

impl About {
    /// The JSON of it.
    #[must_use]
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads what [`Part::About`] has; what is no such JSON says nothing.
    #[must_use]
    pub fn read(text: &str) -> About {
        serde_json::from_str(text).unwrap_or_default()
    }
}

/// Part of a trace.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Part<'a> {
    /// The trace begins: the first part a traced run says.
    Began(Began),
    /// What the trace is of ([`About::text`]).
    About(&'a str),
    /// The next text.
    Text(&'a str),
    /// The next stack: return addresses in the program, innermost first,
    /// each as an address of the program's file.
    Stack(Vec<u64>),
    /// Where in the code an address of a stack is.
    Place(Place),
    /// A process, before anything else is said of it or its threads, and
    /// again when it runs another program.
    Process {
        /// Its number.
        process: u64,
        /// The one that started it; 0 for the app itself.
        parent: u64,
        /// The text of its program's name.
        name: u32,
    },
    /// A thread, before anything else is said of it, and again when it
    /// takes a name.
    Thread {
        /// Its number.
        thread: u64,
        /// Its process.
        process: u64,
        /// The text of its name, 0 while it has none.
        name: u32,
    },
    /// A call of the system that returned.
    Call(Call),
    /// The data of the call before, with `--data` alone: the first of what
    /// it gave to the system, and of what it got.
    Data {
        /// What the program gave.
        input: &'a [u8],
        /// What it got.
        output: &'a [u8],
    },
    /// Something the app says it did.
    Span(Span),
    /// A frame of a window's, once it was shown or given up.
    Frame(Frame),
    /// Something is missing here.
    Lost {
        /// When that was heard.
        time_ns: u64,
        /// What.
        what: Lost,
        /// How many, at least.
        count: u64,
    },
    /// The app ended: the last part a traced run says.
    Ended(Ended),
}

/// How a trace begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Began {
    /// The time of day, in milliseconds since 1970.
    pub unix_ms: u64,
    /// Whether it has the data of reads and writes.
    pub data: bool,
}

/// A line of the code that an address of a stack is at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The return address, as a stack has it.
    pub address: u64,
    /// The text of the file's path, below the app's folder.
    pub file: u32,
    /// The line, counted from 1.
    pub line: u32,
}

/// What a call went to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum To {
    /// The system itself: memory, threads, clocks.
    #[default]
    System = 0,
    /// A file or a folder.
    File = 1,
    /// A service of Dukovo's.
    Service = 2,
    /// Another computer.
    Network = 3,
    /// The desktop, which shows the app's windows.
    Desktop = 4,
    /// Another thread or process, or something made by the app: a pipe, an
    /// event, a wait for any of several.
    Wait = 5,
}

impl To {
    /// All, each at its number.
    pub const ALL: [To; 6] =
        [To::System, To::File, To::Service, To::Network, To::Desktop, To::Wait];

    /// The one of the number `number`; [`To::System`] for one that a later
    /// version has.
    #[must_use]
    pub fn of(number: u64) -> To {
        usize::try_from(number).ok().and_then(|at| To::ALL.get(at).copied()).unwrap_or_default()
    }
}

/// A call of the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Call {
    /// The thread that made it.
    pub thread: u64,
    /// When it began.
    pub start_ns: u64,
    /// How long it took.
    pub took_ns: u64,
    /// How much of that the thread was off the processor.
    pub waited_ns: u64,
    /// The text of its name: `file.read`.
    pub name: u32,
    /// What it went to.
    pub to: To,
    /// The text of that: a path, a service, an address. 0 if unknown.
    pub subject: u32,
    /// How many bytes it moved.
    pub amount: u64,
    /// The text of the error it returned, 0 if it went well.
    pub error: u32,
    /// The stack it was made from, 0 if unknown.
    pub stack: u32,
}

/// What an app was doing in a stretch of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Doing {
    /// What the app itself names, with `dukui::span!`.
    #[default]
    Own = 0,
    /// Everything that one event led to: commands, then what they changed.
    Turn = 1,
    /// A command, by its name.
    Command = 2,
    /// The view of a component, by its type.
    View = 3,
    /// The layout of a window.
    Layout = 4,
    /// The picture of a window, made as a list of what to draw.
    Paint = 5,
    /// The drawing of that list, on a thread of its own.
    Draw = 6,
}

impl Doing {
    /// All, each at its number.
    pub const ALL: [Doing; 7] = [
        Doing::Own,
        Doing::Turn,
        Doing::Command,
        Doing::View,
        Doing::Layout,
        Doing::Paint,
        Doing::Draw,
    ];

    /// The one of the number `number`; [`Doing::Own`] for one that a later
    /// version has.
    #[must_use]
    pub fn of(number: u64) -> Doing {
        let at = usize::try_from(number).ok();
        at.and_then(|at| Doing::ALL.get(at).copied()).unwrap_or_default()
    }
}

/// A stretch of what an app did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// The thread that did it.
    pub thread: u64,
    /// When it began.
    pub start_ns: u64,
    /// How long it took.
    pub took_ns: u64,
    /// What it was.
    pub doing: Doing,
    /// The text of its name, 0 if it has none.
    pub name: u32,
    /// The text of the path of the file it is in, 0 if unknown.
    pub file: u32,
    /// The line in that.
    pub line: u32,
    /// Whether a person asked for it: a command from a key or a click.
    pub by_person: bool,
    /// The number of the frame it was for, 0 if for none.
    pub frame: u64,
}

/// A frame of a window's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// Its number, from 1 on, over all windows of the app.
    pub number: u64,
    /// The thread that made it.
    pub thread: u64,
    /// When its making began.
    pub start_ns: u64,
    /// How long it took until the desktop had it.
    pub took_ns: u64,
    /// When it was due on the screen; 0 if the app could not tell.
    pub due_ns: u64,
    /// When it was on the screen; 0 for one that never was.
    pub shown_ns: u64,
    /// How long the screen shows one picture; 0 if unknown.
    pub refresh_ns: u64,
}

/// What is missing in a trace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lost {
    /// Calls that came faster than they could be passed on.
    #[default]
    Calls = 0,
    /// Spans and frames for which the app had no room.
    Marks = 1,
}

/// How a trace ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// When.
    pub time_ns: u64,
    /// The app's exit code, 128 and the signal's number if a signal ended
    /// it.
    pub code: i32,
    /// How long the app ran on a processor, all its threads together; 0 if
    /// that is not known.
    pub ran_ns: u64,
    /// How much longer its calls took for being watched.
    pub spent_ns: u64,
}

impl Ended {
    /// By how many percent the app ran slower for being watched, if that is
    /// known: what watching took to what the app took without it.
    #[must_use]
    pub fn slower_by(&self) -> Option<u64> {
        let own = self.ran_ns.checked_sub(self.spent_ns).filter(|&own| own > 0)?;
        Some((u128::from(self.spent_ns) * 100 / u128::from(own)).try_into().unwrap_or(u64::MAX))
    }
}

/// The numbers a [`Part`] of each kind has.
mod kind {
    pub(super) const BEGAN: u8 = 1;
    pub(super) const ABOUT: u8 = 2;
    pub(super) const TEXT: u8 = 3;
    pub(super) const STACK: u8 = 4;
    pub(super) const PLACE: u8 = 5;
    pub(super) const PROCESS: u8 = 6;
    pub(super) const THREAD: u8 = 7;
    pub(super) const CALL: u8 = 8;
    pub(super) const DATA: u8 = 9;
    pub(super) const SPAN: u8 = 10;
    pub(super) const FRAME: u8 = 11;
    pub(super) const LOST: u8 = 12;
    pub(super) const ENDED: u8 = 13;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One part of each kind, with every field another.
    fn one_of_each() -> Vec<Part<'static>> {
        vec![
            Part::Began(Began { unix_ms: 1_766_600_000_000, data: true }),
            Part::About("{\"name\":\"Notes\"}"),
            Part::Text("file.read"),
            Part::Text(""),
            Part::Stack(vec![0x12_3456, 0x12_0000, u64::MAX]),
            Part::Stack(Vec::new()),
            Part::Place(Place { address: 0x12_3456, file: 3, line: 131 }),
            Part::Process { process: 412, parent: 7, name: 2 },
            Part::Thread { thread: 413, process: 412, name: 1 },
            Part::Call(Call {
                thread: 413,
                start_ns: 5_000_000,
                took_ns: 9_400_000,
                waited_ns: 8_000_000,
                name: 1,
                to: To::Desktop,
                subject: 2,
                amount: 217_088,
                error: 4,
                stack: 1,
            }),
            Part::Data { input: b"ab", output: b"" },
            // A call that began before the one before it, on another thread.
            Part::Call(Call { thread: 414, start_ns: 4_000_000, ..Call::default() }),
            Part::Span(Span {
                thread: 413,
                start_ns: 4_900_000,
                took_ns: 31_000_000,
                doing: Doing::Draw,
                name: 5,
                file: 6,
                line: 131,
                by_person: true,
                frame: 88,
            }),
            Part::Frame(Frame {
                number: 88,
                thread: 413,
                start_ns: 4_800_000,
                took_ns: 31_000_000,
                due_ns: 16_600_000,
                shown_ns: 50_000_000,
                refresh_ns: 16_666_667,
            }),
            Part::Frame(Frame { number: 89, start_ns: 50_000_001, ..Frame::default() }),
            Part::Lost { time_ns: 60_000_000, what: Lost::Marks, count: 3 },
            Part::Ended(Ended {
                time_ns: 6_200_000_000,
                code: -1,
                ran_ns: 1_060_000_000,
                spent_ns: 60_000_000,
            }),
        ]
    }

    fn written(parts: &[Part<'_>]) -> Vec<u8> {
        let mut writer = Writer::default();
        parts.iter().for_each(|part| writer.put(part));
        writer.take()
    }

    fn read_all(mut bytes: &[u8]) -> Vec<Part<'_>> {
        let mut reader = Reader::default();
        let mut parts = Vec::new();
        while let Some((part, length)) = reader.next(bytes).unwrap() {
            parts.extend(part);
            bytes = &bytes[length..];
        }
        assert_eq!(bytes, b"");
        parts
    }

    #[test]
    fn every_part_is_read_as_it_was_written() {
        let parts = one_of_each();
        assert_eq!(read_all(&written(&parts)), parts);
    }

    #[test]
    fn a_part_that_is_not_whole_waits_for_the_rest() {
        let bytes = written(&one_of_each());
        let whole = read_all(&bytes);
        let (mut reader, mut parts, mut from) = (Reader::default(), Vec::new(), 0);
        for to in 0..=bytes.len() {
            while let Some((part, length)) = reader.next(&bytes[from..to]).unwrap() {
                parts.extend(part);
                from += length;
            }
        }
        assert_eq!(parts, whole);
    }

    #[test]
    fn a_later_versions_parts_and_fields_are_passed_over() {
        // A kind that is not known, and a place with a column behind it.
        let bytes = [200, 3, 1, 2, 3, 5, 5, 9, 3, 0x83, 1, 7];
        let parts = read_all(&bytes);
        assert_eq!(parts, [Part::Place(Place { address: 9, file: 3, line: 131 })]);
    }

    #[test]
    fn what_no_writer_writes_is_malformed_and_never_more_than_it_is() {
        // A length past the most, a number with no end, a text that is no
        // UTF-8, a stack that is too deep and a call that is cut off.
        let too_long = [3, 0xff, 0xff, 0xff, 0x7f];
        let no_end = [3, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        let no_text = [3, 1, 0xff];
        let mut deep = vec![4, 65];
        deep.extend([0; 65]);
        let cut = [8, 1, 0];
        for bytes in [&too_long[..], &no_end, &no_text, &deep, &cut] {
            assert!(Reader::default().next(bytes).is_err(), "{bytes:?}");
        }
    }

    #[test]
    fn a_text_and_a_stack_are_cut_to_what_a_reader_takes() {
        let text = "\u{e9}".repeat(TEXT_MOST);
        let stack = vec![1; STACK_MOST + 1];
        let data = vec![7; PART_MOST];
        let parts =
            [Part::Text(&text), Part::Stack(stack), Part::Data { input: &data, output: &data }];
        let bytes = written(&parts);
        let read = read_all(&bytes);
        let [Part::Text(text), Part::Stack(stack), Part::Data { input, output }] = &read[..] else {
            panic!("{read:?}")
        };
        assert_eq!((text.len(), stack.len()), (TEXT_MOST, STACK_MOST));
        assert!(input.len() == output.len() && input.len() < PART_MOST / 2);
    }

    #[test]
    fn a_call_takes_some_twenty_bytes() {
        let call = Call {
            thread: 1413,
            start_ns: 6_000_000_000,
            took_ns: 1_800,
            name: 12,
            to: To::File,
            subject: 1312,
            amount: 4096,
            stack: 811,
            ..Call::default()
        };
        let before = Call { start_ns: call.start_ns - 700_000, ..call };
        let first = written(&[Part::Call(before)]).len();
        let both = written(&[Part::Call(before), Part::Call(call)]).len();
        assert!(both - first <= 20, "{}", both - first);
    }

    #[test]
    fn what_watching_costs_is_told_against_what_the_app_does_itself() {
        let ended = |ran_ns, spent_ns| Ended { ran_ns, spent_ns, ..Ended::default() };
        assert_eq!(ended(1_060, 60).slower_by(), Some(6));
        assert_eq!(ended(1_060, 0).slower_by(), Some(0));
        assert_eq!(ended(0, 0).slower_by(), None);
        assert_eq!(ended(50, 60).slower_by(), None);
    }

    #[test]
    fn each_kind_is_at_its_number() {
        for (at, to) in To::ALL.into_iter().enumerate() {
            assert_eq!((to as usize, To::of(at as u64)), (at, to));
        }
        for (at, doing) in Doing::ALL.into_iter().enumerate() {
            assert_eq!((doing as usize, Doing::of(at as u64)), (at, doing));
        }
        assert_eq!((To::of(200), Doing::of(200)), (To::System, Doing::Own));
    }
}
