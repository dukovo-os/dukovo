// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app under development says of itself in its trace (ADR 1249):
//! marks, each a stretch of what it did, a frame it showed, or how many
//! marks it had no room for. An app made with DukUI writes them to a pipe
//! that `bundle develop --trace` opens for it, whose number the environment
//! variable [`VARIABLE`] has, and the runner at the other end puts them
//! between the calls the kernel saw.
//!
//! Marking must not change what is measured. A mark is put in memory its
//! thread has already ([`Room`]), and a thread writes what it has when the
//! outermost thing it marked ends, or when the next mark does not fit. The
//! pipe never makes it wait: a pipe that is full refuses the marks, and
//! the thread says with its next ones how many are missing.
//!
//! The reader has nothing but the app's word, so it takes any bytes
//! ([`read`]): what is no mark ends the marks.

use std::io;
use std::os::fd::{AsFd, OwnedFd};

/// The environment variable with the number of the descriptor that marks
/// are written to.
pub const VARIABLE: &str = "DUKUI_MARKS";

/// The most bytes written at once: what a pipe takes whole or not at all
/// (PIPE_BUF), so that no mark is torn and those of two threads do not mix.
pub const WRITE_MOST: usize = 4096;

/// The longest name, and the longest path of a file, that a mark has: the
/// start of a longer name, the end of a longer path.
pub const TEXT_MOST: usize = 240;

/// The bytes of a mark before its name.
const HEAD: usize = 48;
/// The bytes of a frame after that.
const FRAME: usize = 24;
/// The longest mark.
const MARK_MOST: usize = HEAD + FRAME + 2 * TEXT_MOST;

/// Something an app says of itself. Times are on the monotonic clock
/// ([`crate::time::monotonic_ns`]), which the kernel's records use too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark<'a> {
    /// A stretch of what it did.
    Span(Span<'a>),
    /// A frame that was shown or never will be.
    Frame(Frame),
    /// So many marks did not fit in the pipe before this one.
    Lost(u32),
}

/// A stretch of what an app did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span<'a> {
    /// The number of the thread that did it ([`crate::process::thread`]).
    pub thread: u64,
    /// When it began.
    pub start_ns: u64,
    /// When it ended.
    pub end_ns: u64,
    /// What it was: the number of a `dkv::trace::Doing`.
    pub doing: u8,
    /// Whether a person asked for it.
    pub by_person: bool,
    /// The number of the frame it was for, 0 if for none.
    pub frame: u64,
    /// Whose it is: a component's or a model's name. It is written before
    /// `name`, with a colon between them.
    pub of: &'a str,
    /// Its name.
    pub name: &'a str,
    /// The path of the file it is in, as the compiler has it.
    pub file: &'a str,
    /// The line in that.
    pub line: u32,
}

/// A frame of a window's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The number of the thread that made it.
    pub thread: u64,
    /// Its number, from 1 on, over all of the app's windows.
    pub number: u64,
    /// When its making began.
    pub start_ns: u64,
    /// When the desktop had it.
    pub end_ns: u64,
    /// When it was due on the screen; 0 if unknown.
    pub due_ns: u64,
    /// When it was on the screen; 0 for one that never was.
    pub shown_ns: u64,
    /// How long the screen shows one picture; 0 if unknown.
    pub refresh_ns: u64,
}

/// The numbers of the kinds of marks.
const SPAN: u8 = 1;
const SHOWN: u8 = 2;
const LOST: u8 = 3;

/// A thread's memory for the marks that are not written yet.
#[derive(Debug)]
pub struct Room {
    bytes: [u8; WRITE_MOST],
    /// How many of the bytes hold marks.
    used: usize,
    /// How many marks those are.
    marks: u32,
    /// How many were lost and not told of.
    lost: u32,
}

impl Default for Room {
    fn default() -> Room {
        Room::new()
    }
}

impl Room {
    /// Room without marks.
    #[must_use]
    pub const fn new() -> Room {
        Room { bytes: [0; WRITE_MOST], used: 0, marks: 0, lost: 0 }
    }

    /// Puts `mark` behind the others, which are written to `pipe` first if
    /// it does not fit behind them.
    pub fn put(&mut self, mark: &Mark<'_>, pipe: &OwnedFd) {
        if WRITE_MOST - self.used < MARK_MOST {
            self.write(pipe);
        }
        self.used += encode(mark, &mut self.bytes[self.used..]);
        self.marks += 1;
    }

    /// Writes the marks to `pipe`, if there are any. Where it has no room
    /// for them they are lost, which the next that go through say.
    pub fn write(&mut self, pipe: &OwnedFd) {
        if self.marks == 0 {
            return;
        }
        // What was lost is told of alone: the marks may fill the room.
        if self.lost > 0 {
            let mut bytes = [0; HEAD];
            let length = encode(&Mark::Lost(self.lost), &mut bytes);
            if is_written(pipe, &bytes[..length]) {
                self.lost = 0;
            }
        }
        if self.lost > 0 || !is_written(pipe, &self.bytes[..self.used]) {
            self.lost = self.lost.saturating_add(self.marks);
        }
        (self.used, self.marks) = (0, 0);
    }
}

/// Whether `pipe`, which does not wait, took `bytes`.
fn is_written(pipe: &OwnedFd, bytes: &[u8]) -> bool {
    loop {
        match crate::fd::write(pipe, bytes) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            written => return written.is_ok(),
        }
    }
}

/// Takes the pipe that the program that started this one left it for
/// marks, if it did: `named` has the value of [`VARIABLE`]. Writing to it
/// does not wait.
#[must_use]
pub fn pipe(named: &str) -> Option<OwnedFd> {
    let pipe = crate::fd::handed_down(named.parse().ok()?).ok()?;
    crate::fd::set_nonblocking(pipe.as_fd(), true).ok()?;
    Some(pipe)
}

/// Writes `mark` at the start of `to`, which has [`MARK_MOST`] bytes, or
/// [`HEAD`] for one of what was lost. Returns how many it took.
fn encode(mark: &Mark<'_>, to: &mut [u8]) -> usize {
    let (head, rest) = to.split_at_mut(HEAD);
    head.fill(0);
    let mut put = |at: usize, value: &[u8]| head[at..at + value.len()].copy_from_slice(value);
    let after = match mark {
        Mark::Span(span) => {
            put(2, &[SPAN, span.by_person.into()]);
            put(4, &span.line.to_le_bytes());
            put(8, &span.thread.to_le_bytes());
            put(16, &span.start_ns.to_le_bytes());
            put(24, &span.end_ns.to_le_bytes());
            put(32, &span.frame.to_le_bytes());
            put(40, &[span.doing]);
            let between = if span.of.is_empty() || span.name.is_empty() { "" } else { ": " };
            let mut name = 0;
            for part in [span.of, between, span.name] {
                let part = &part[..part.floor_char_boundary(TEXT_MOST - name)];
                rest[name..name + part.len()].copy_from_slice(part.as_bytes());
                name += part.len();
            }
            let from = span.file.ceil_char_boundary(span.file.len().saturating_sub(TEXT_MOST));
            let file = &span.file[from..];
            rest[name..name + file.len()].copy_from_slice(file.as_bytes());
            put(42, &(name as u16).to_le_bytes());
            put(44, &(file.len() as u16).to_le_bytes());
            name + file.len()
        }
        Mark::Frame(frame) => {
            put(2, &[SHOWN]);
            put(8, &frame.thread.to_le_bytes());
            put(16, &frame.start_ns.to_le_bytes());
            put(24, &frame.end_ns.to_le_bytes());
            put(32, &frame.number.to_le_bytes());
            let times = [frame.due_ns, frame.shown_ns, frame.refresh_ns];
            for (to, time) in rest.as_chunks_mut::<8>().0.iter_mut().zip(times) {
                *to = time.to_le_bytes();
            }
            FRAME
        }
        Mark::Lost(count) => {
            put(2, &[LOST]);
            put(4, &count.to_le_bytes());
            0
        }
    };
    let size = HEAD + after;
    put(0, &(size as u16).to_le_bytes());
    size
}

/// How many of `bytes`, from the front, are whole marks, and how many marks
/// those are. What is no mark is all of the rest, as nothing after it can be
/// read.
#[must_use]
pub fn whole(bytes: &[u8]) -> (usize, u64) {
    let (mut at, mut count) = (0, 0);
    while let Some(size) = bytes[at..].first_chunk::<2>() {
        let size = usize::from(u16::from_le_bytes(*size));
        if size < HEAD {
            return (bytes.len(), count);
        }
        if bytes.len() - at < size {
            break;
        }
        (at, count) = (at + size, count + 1);
    }
    (at, count)
}

/// The mark that `bytes` start with, and how many bytes it has. None for
/// what is no mark, or not a whole one.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<(Mark<'_>, usize)> {
    let head = bytes.first_chunk::<HEAD>()?;
    let short = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
    let number = |at: usize| head[at..].first_chunk().map_or(0, |bytes| u64::from_le_bytes(*bytes));
    let size = usize::from(short(0));
    let rest = bytes.get(HEAD..size)?;
    let line = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let (thread, start_ns, end_ns) = (number(8), number(16), number(24));
    let mark = match head[2] {
        SPAN => {
            let (name, rest) = rest.split_at_checked(short(42).into())?;
            let file = rest.get(..short(44).into())?;
            Mark::Span(Span {
                thread,
                start_ns,
                end_ns,
                doing: head[40],
                by_person: head[3] & 1 != 0,
                frame: number(32),
                of: "",
                name: std::str::from_utf8(name).ok()?,
                file: std::str::from_utf8(file).ok()?,
                line,
            })
        }
        SHOWN => {
            let (times, _) = rest.as_chunks::<8>();
            let &[due, shown, refresh] = times.first_chunk()?;
            let [due_ns, shown_ns, refresh_ns] = [due, shown, refresh].map(u64::from_le_bytes);
            let number = number(32);
            Mark::Frame(Frame { thread, number, start_ns, end_ns, due_ns, shown_ns, refresh_ns })
        }
        LOST => Mark::Lost(line),
        _ => return None,
    };
    Some((mark, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(mut bytes: &[u8]) -> Vec<Mark<'_>> {
        let mut marks = Vec::new();
        while let Some((mark, size)) = read(bytes) {
            marks.push(mark);
            bytes = &bytes[size..];
        }
        assert_eq!(bytes, b"");
        marks
    }

    /// What is in `pipe` now.
    fn drained(pipe: &OwnedFd) -> Vec<u8> {
        let mut bytes = vec![0; 1 << 20];
        let read = crate::fd::read(pipe, &mut bytes).unwrap_or(0);
        bytes.truncate(read);
        bytes
    }

    fn pipes() -> (OwnedFd, OwnedFd) {
        let (reads, writes) = crate::fd::pipe().unwrap();
        crate::fd::set_nonblocking(&reads, true).unwrap();
        crate::fd::set_nonblocking(&writes, true).unwrap();
        (reads, writes)
    }

    #[test]
    fn marks_are_read_as_they_were_put_and_a_name_has_whose_it_is() {
        let (reads, writes) = pipes();
        let mut room = Room::new();
        let span = Span {
            thread: 7,
            start_ns: 100,
            end_ns: 250,
            doing: 2,
            by_person: true,
            frame: 3,
            of: "Library",
            name: "Sort",
            file: "src/library.rs",
            line: 131,
        };
        let frame = Frame {
            thread: 8,
            number: 3,
            start_ns: 90,
            end_ns: 300,
            due_ns: 400,
            shown_ns: 0,
            refresh_ns: 16,
        };
        room.put(&Mark::Span(span), &writes);
        room.put(&Mark::Frame(frame), &writes);
        assert_eq!(drained(&reads), b"", "marks are written when their thread says so");
        room.write(&writes);
        let bytes = drained(&reads);
        let named = Span { of: "", name: "Library: Sort", ..span };
        assert_eq!(all(&bytes), [Mark::Span(named), Mark::Frame(frame)]);
        room.write(&writes);
        assert_eq!(drained(&reads), b"");
    }

    #[test]
    fn a_full_pipe_loses_marks_and_the_next_that_go_through_say_how_many() {
        let (reads, writes) = pipes();
        while crate::fd::write(&writes, &[0; WRITE_MOST]).is_ok() {}
        let mut room = Room::new();
        let mark = Mark::Span(Span { name: "sync", ..Span::default() });
        for _ in 0..3 {
            room.put(&mark, &writes);
        }
        room.write(&writes);
        while !drained(&reads).is_empty() {}
        room.put(&mark, &writes);
        room.write(&writes);
        assert_eq!(all(&drained(&reads)), [Mark::Lost(3), mark]);
    }

    #[test]
    fn a_name_is_cut_at_its_end_and_a_path_at_its_start() {
        let long = "\u{e9}".repeat(TEXT_MOST);
        let path = format!("/{long}/a.rs");
        let span = Span { of: &long, name: "Sort", file: &path, ..Span::default() };
        let mut bytes = [0; MARK_MOST];
        let size = encode(&Mark::Span(span), &mut bytes);
        let Some((Mark::Span(read), taken)) = read(&bytes[..size]) else { panic!() };
        assert_eq!((read.name.len(), taken), (TEXT_MOST, size));
        assert!(read.file.ends_with("/a.rs") && read.file.len() <= TEXT_MOST);
    }

    #[test]
    fn what_is_no_mark_is_none() {
        let mut bytes = [0; MARK_MOST];
        let span = Mark::Span(Span { name: "a", file: "b", ..Span::default() });
        let size = encode(&span, &mut bytes);
        assert_eq!(read(&bytes[..size - 1]), None);
        for (at, value) in [(2, 9), (0, 3), (42, 200), (HEAD, 0xff)] {
            let mut wrong = bytes;
            wrong[at] = value;
            assert_eq!(read(&wrong[..size]), None, "{at}");
        }
        let mut short = [0; MARK_MOST];
        encode(&Mark::Frame(Frame::default()), &mut short);
        short[0] = (HEAD + 8) as u8;
        assert_eq!(read(&short), None);
    }
}
