// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks in a build that has them.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::os::fd::OwnedFd;
use std::sync::OnceLock;
use std::time::Duration;

use dukui_platform::WindowId;
use sysapi::marks::{self, Frame, Mark, Room};
use sysapi::time::monotonic_ns;

use crate::render::Record;

/// Where marks go; none in an app that nobody traces.
static PIPE: OnceLock<OwnedFd> = OnceLock::new();

/// A turn or a layout that nothing was marked in and that took less is not
/// worth a mark: most events of a pointer that moves lead to one.
const NOTHING_NS: u64 = 50_000;

/// What a thread was doing: the numbers of `dkv::trace::Doing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Own = 0,
    Turn = 1,
    Command = 2,
    View = 3,
    Layout = 4,
    Paint = 5,
    Draw = 6,
}

/// What a thread keeps for its marks.
struct Thread {
    room: Room,
    /// Its number, 0 until it is asked for.
    number: u64,
    /// How many spans it is in.
    depth: u32,
    /// How many marks it has put.
    put: u64,
}

thread_local! {
    static THREAD: RefCell<Thread> = const {
        RefCell::new(Thread { room: Room::new(), number: 0, depth: 0, put: 0 })
    };
}

/// Does `work` with what this thread keeps. Nothing for a thread that is
/// ending, whose memory is gone.
fn with_thread(work: impl FnOnce(&mut Thread)) {
    let _ = THREAD.try_with(|thread| {
        let mut thread = thread.borrow_mut();
        if thread.number == 0 {
            thread.number = sysapi::process::thread();
        }
        work(&mut thread);
    });
}

/// Takes the pipe that who traces this app opened for its marks. The app
/// calls it once, before it does anything worth one.
pub(crate) fn start() {
    let named = std::env::var(marks::VARIABLE).ok();
    if let Some(pipe) = named.and_then(|named| marks::pipe(&named)) {
        let _ = PIPE.set(pipe);
    }
}

/// What [`span!`](crate::span) gives: a stretch of work, until it is
/// dropped.
#[must_use = "a span ends where it is dropped, so it is held: let _span = .."]
#[derive(Debug)]
pub struct Span {
    /// When it began; none in an app that nobody traces.
    began: Option<u64>,
    doing: Doing,
    of: &'static str,
    name: &'static str,
    file: &'static str,
    line: u32,
    by_person: bool,
    frame: u64,
    /// How many marks its thread had put as it began.
    put: u64,
    /// It ends on the thread it began on.
    stays: PhantomData<*const ()>,
}

impl Span {
    /// What `span!` becomes.
    #[doc(hidden)]
    #[inline]
    pub fn own(name: &'static str, file: &'static str, line: u32) -> Span {
        let mut span = Span::new(Doing::Own);
        (span.name, span.file, span.line) = (name, file, line);
        span
    }

    #[inline]
    fn new(doing: Doing) -> Span {
        let mut span = Span {
            began: None,
            doing,
            of: "",
            name: "",
            file: "",
            line: 0,
            by_person: false,
            frame: 0,
            put: 0,
            stays: PhantomData,
        };
        if PIPE.get().is_some() {
            span.begin();
        }
        span
    }

    #[cold]
    fn begin(&mut self) {
        with_thread(|thread| {
            thread.depth += 1;
            self.put = thread.put;
        });
        self.began = Some(monotonic_ns());
    }

    #[cold]
    fn end(&self, start_ns: u64, pipe: &OwnedFd) {
        let end_ns = monotonic_ns();
        with_thread(|thread| {
            thread.depth = thread.depth.saturating_sub(1);
            let is_nothing = matches!(self.doing, Doing::Turn | Doing::Layout)
                && self.put == thread.put
                && end_ns.saturating_sub(start_ns) < NOTHING_NS;
            if !is_nothing {
                let mark = Mark::Span(marks::Span {
                    thread: thread.number,
                    start_ns,
                    end_ns,
                    doing: self.doing as u8,
                    by_person: self.by_person,
                    frame: self.frame,
                    of: self.of,
                    name: self.name,
                    file: self.file,
                    line: self.line,
                });
                thread.room.put(&mark, pipe);
                thread.put += 1;
            }
            // The thread may sleep now.
            if thread.depth == 0 {
                thread.room.write(pipe);
            }
        });
    }
}

impl Drop for Span {
    #[inline]
    fn drop(&mut self) {
        if let Some(began) = self.began
            && let Some(pipe) = PIPE.get()
        {
            self.end(began, pipe);
        }
    }
}

/// Everything that one batch of events leads to.
#[inline]
pub(crate) fn turn() -> Span {
    Span::new(Doing::Turn)
}

/// The `run` of `of`, a component or a model, with the command `id`.
#[inline]
pub(crate) fn command(of: &'static str, id: &'static str, by_person: bool) -> Span {
    // The ID starts with the prefix of its type, which `of` says better.
    let name = id.rsplit('.').next().unwrap_or(id);
    let mut span = Span::new(Doing::Command);
    (span.of, span.name, span.by_person) = (last(of), name, by_person);
    span
}

/// The `view` of the component `of`.
#[inline]
pub(crate) fn view(of: &'static str) -> Span {
    let mut span = Span::new(Doing::View);
    span.name = last(of);
    span
}

/// A window's layout.
#[inline]
pub(crate) fn layout() -> Span {
    Span::new(Doing::Layout)
}

/// The making of a window's picture, once it is laid out.
#[inline]
pub(crate) fn paint() -> Span {
    Span::new(Doing::Paint)
}

/// The drawing of the frame `number` of `window`.
#[inline]
pub(crate) fn draw(window: WindowId, number: u64) -> Span {
    let mut span = Span::new(Doing::Draw);
    span.frame = numbered(window, number);
    span
}

/// The frame `record` of `window` was shown, or never will be, on a screen
/// that shows each picture for `refresh`.
pub(crate) fn shown(window: WindowId, record: &Record, refresh: Option<Duration>) {
    let Some(pipe) = PIPE.get() else { return };
    let nanos = |time: Duration| u64::try_from(time.as_nanos()).unwrap_or(0);
    with_thread(|thread| {
        let frame = Frame {
            thread: thread.number,
            number: numbered(window, record.number),
            start_ns: record.build.map_or(record.render, |(start, _)| start),
            end_ns: record.commit,
            due_ns: record.predicted,
            shown_ns: record.presented.unwrap_or(0),
            refresh_ns: refresh.map_or(0, nanos),
        };
        thread.room.put(&Mark::Frame(frame), pipe);
        thread.put += 1;
        if thread.depth == 0 {
            thread.room.write(pipe);
        }
    });
}

/// The number a frame has among those of all windows: each counts its own.
fn numbered(window: WindowId, number: u64) -> u64 {
    u64::from(window.0) << 40 | number & ((1 << 40) - 1)
}

/// The name of the type `name` without the modules it is in and without its
/// arguments.
fn last(name: &'static str) -> &'static str {
    let plain = name.split('<').next().unwrap_or(name);
    plain.rsplit("::").next().unwrap_or(plain)
}

#[cfg(test)]
mod tests;
