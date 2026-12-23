// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the UI thread waits: for its platform's connection, for the
//! other descriptors it reads, for a wake from another thread, and for
//! its next timer, all in one poll(2) (section 38.1 of the design).
//!
//! Another thread wakes the UI thread through a [`Waker`], which writes
//! one byte to a pipe the loop reads. The pipe never blocks a writer: a
//! full pipe already means the UI thread will wake, so a write that
//! finds it full is dropped. What the other thread has for the UI
//! thread goes by a channel of its own; the byte only says to look.
//!
//! A timer wakes the loop at its deadline, counted to the nanosecond
//! (`sysapi::poll::poll_until`), so it is never early and late only by
//! how long the kernel takes to run the thread again.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::time::Instant;

use sysapi::poll::{PollFd, poll_until};

use crate::{Interest, Platform, PlatformError};

/// Wakes the UI thread's loop from any thread.
#[derive(Clone, Debug)]
pub struct Waker {
    end: Arc<OwnedFd>,
}

impl Waker {
    /// Wakes the loop: its next wait, or the one going on, ends with
    /// [`Woke::woken`]. Never blocks, and never fails where it matters:
    /// a pipe that is full or gone has a loop that wakes or is gone.
    pub fn wake(&self) {
        loop {
            match sysapi::fd::write(self.end.as_fd(), &[1]) {
                // A signal came before the byte went in: nothing woke
                // the loop yet.
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // A full pipe (EAGAIN) holds bytes the loop has yet to
                // read, so it wakes anyway; a pipe with no reader (EPIPE)
                // has no loop to wake.
                Ok(_) | Err(_) => return,
            }
        }
    }
}

/// `fds` with nothing in it and no borrow, in the room it had. Collecting
/// through an iterator that takes nothing reuses the list's memory, as
/// the standard library does for a source and a result of one size.
fn emptied(fds: Vec<PollFd<'_>>) -> Vec<PollFd<'static>> {
    fds.into_iter().map_while(|_| None).collect()
}

/// A timer of the loop's, by the number it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timer(u64);

/// A descriptor the loop waits on beside the platform's, and what it
/// found of it.
#[derive(Debug)]
pub struct Source<'fd> {
    fd: BorrowedFd<'fd>,
    read: bool,
    write: bool,
    readable: bool,
    writable: bool,
}

impl<'fd> Source<'fd> {
    /// Waits for `fd` to be readable.
    pub fn read(fd: BorrowedFd<'fd>) -> Source<'fd> {
        Source { fd, read: true, write: false, readable: false, writable: false }
    }

    /// Waits for `fd` to be readable or writable.
    pub fn read_write(fd: BorrowedFd<'fd>) -> Source<'fd> {
        Source { fd, read: true, write: true, readable: false, writable: false }
    }

    /// Waits for `fd` to be writable, whatever there is to read.
    pub fn write(fd: BorrowedFd<'fd>) -> Source<'fd> {
        Source { fd, read: false, write: true, readable: false, writable: false }
    }

    /// Whether the last wait found it readable, or its other end
    /// closed, which a read then says.
    pub fn readable(&self) -> bool {
        self.readable
    }

    /// Whether the last wait found it writable.
    pub fn writable(&self) -> bool {
        self.writable
    }
}

/// How a wait ended, beside what each source found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Woke {
    /// Another thread woke the loop.
    pub woken: bool,
    /// The timers whose deadlines passed, the earliest first. Each is
    /// gone from the loop.
    pub timers: Vec<Timer>,
}

/// The UI thread's loop: its wake-up pipe and its timers.
pub struct EventLoop {
    /// The pipe's end the loop reads.
    woken: OwnedFd,
    waker: Waker,
    /// The list of descriptors each wait hands to poll, kept empty
    /// between waits for its room.
    fds: Vec<PollFd<'static>>,
    /// The timers, by deadline, and each one's deadline by its number.
    timers: BTreeSet<(Instant, Timer)>,
    deadlines: HashMap<Timer, Instant>,
    /// The number the next timer is given.
    next: u64,
}

impl fmt::Debug for EventLoop {
    /// Leaves out the list of descriptors, which is empty between waits
    /// and has no `Debug` of its own.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("EventLoop")
            .field("woken", &self.woken)
            .field("waker", &self.waker)
            .field("timers", &self.timers)
            .field("deadlines", &self.deadlines)
            .field("next", &self.next)
            .finish_non_exhaustive()
    }
}

impl EventLoop {
    /// A loop with no timers.
    ///
    /// # Errors
    ///
    /// When no descriptor is free for the wake-up pipe.
    pub fn new() -> io::Result<EventLoop> {
        let (woken, end) = sysapi::fd::pipe()?;
        sysapi::fd::set_nonblocking(&woken, true)?;
        sysapi::fd::set_nonblocking(&end, true)?;
        let waker = Waker { end: Arc::new(end) };
        Ok(EventLoop {
            woken,
            waker,
            fds: Vec::new(),
            timers: BTreeSet::new(),
            deadlines: HashMap::new(),
            next: 0,
        })
    }

    /// What wakes the loop from another thread.
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// A timer that ends a wait at `deadline`, or the next wait if it
    /// has passed.
    pub fn at(&mut self, deadline: Instant) -> Timer {
        let timer = Timer(self.next);
        self.next += 1;
        self.timers.insert((deadline, timer));
        self.deadlines.insert(timer, deadline);
        timer
    }

    /// Cancels `timer`. Returns whether it was waiting: a timer whose
    /// deadline passed was given back by the wait that found it.
    pub fn cancel(&mut self, timer: Timer) -> bool {
        let Some(deadline) = self.deadlines.remove(&timer) else { return false };
        self.timers.remove(&(deadline, timer))
    }

    /// The earliest deadline of a timer that waits.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.timers.first().map(|(deadline, _)| *deadline)
    }

    /// Waits until a source is ready, another thread wakes the loop, a
    /// timer's deadline passes, or `until` does, if it is given; with
    /// none of these to come, for as long as it takes.
    ///
    /// # Errors
    ///
    /// When poll fails for a reason but a signal, which ends the wait as
    /// if nothing came.
    pub fn wait(&mut self, sources: &mut [Source<'_>], until: Option<Instant>) -> io::Result<Woke> {
        self.poll(None, sources, until).map(|(woke, _)| woke)
    }

    /// Waits as [`EventLoop::wait`] does, for `platform` too: gets it
    /// ready, waits on its descriptor with `sources`, and has it read
    /// what came. A platform that holds events already is not waited
    /// for: the loop only looks at what else is ready.
    ///
    /// # Errors
    ///
    /// When the window server is gone, or poll fails as
    /// [`EventLoop::wait`] says.
    pub fn wait_with(
        &mut self,
        platform: &mut dyn Platform,
        sources: &mut [Source<'_>],
    ) -> Result<Woke, PlatformError> {
        let interest = platform.prepare()?;
        let until = match interest {
            Interest::Nothing => Some(Instant::now()),
            Interest::Read | Interest::ReadWrite => platform.deadline(),
        };
        let watched = platform.fd().filter(|_| interest != Interest::Nothing);
        let (woke, (readable, writable)) =
            self.poll(watched.map(|fd| (fd, interest)), sources, until)?;
        platform.ready(readable, writable)?;
        Ok(woke)
    }

    /// The one poll: of `first`, a platform's descriptor and what it is
    /// waited for, of `sources` and of the wake-up pipe, until the
    /// earlier of the next timer and `until`. Returns how the wait
    /// ended, and whether `first` was readable and writable.
    fn poll(
        &mut self,
        first: Option<(BorrowedFd<'_>, Interest)>,
        sources: &mut [Source<'_>],
        until: Option<Instant>,
    ) -> io::Result<(Woke, (bool, bool))> {
        let deadline = match (self.next_deadline(), until) {
            (Some(timer), Some(until)) => Some(timer.min(until)),
            (timer, until) => timer.or(until),
        };
        let events = |read: bool, write: bool| {
            (if read { libc::POLLIN } else { 0 }) | (if write { libc::POLLOUT } else { 0 })
        };
        let mut fds = std::mem::take(&mut self.fds);
        fds.reserve(sources.len() + 2);
        fds.push(PollFd::new(self.woken.as_fd(), libc::POLLIN));
        let platform = first.map(|(fd, interest)| (fd, interest == Interest::ReadWrite));
        fds.push(PollFd::optional(
            platform.map(|(fd, _)| fd),
            events(true, platform.is_some_and(|(_, write)| write)),
        ));
        let wanted = |source: &Source<'_>| events(source.read, source.write);
        fds.extend(sources.iter().map(|source| PollFd::new(source.fd, wanted(source))));
        let polled = match poll_until(&mut fds, deadline) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => false,
            Err(error) => return Err(error),
            Ok(_) => true,
        };
        // What poll found, where it found something. Hanging up or an
        // error is readable: the read says which.
        let found = |fd: &PollFd<'_>| {
            let revents = if polled { fd.revents() } else { 0 };
            let readable = revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0;
            (readable, revents & libc::POLLOUT != 0)
        };
        for (source, fd) in sources.iter_mut().zip(&fds[2..]) {
            (source.readable, source.writable) = found(fd);
        }
        let first = found(&fds[1]);
        let woken = found(&fds[0]).0;
        self.fds = emptied(fds);
        if woken {
            self.drain();
        }
        Ok((Woke { woken, timers: self.expired(Instant::now()) }, first))
    }

    /// Reads the wake-up pipe empty: one wait answers every wake that
    /// came before it.
    fn drain(&self) {
        let mut bytes = [0; 64];
        while sysapi::fd::read(self.woken.as_fd(), &mut bytes).is_ok_and(|read| read > 0) {}
    }

    /// Takes the timers whose deadlines are at or before `now`, the
    /// earliest first.
    fn expired(&mut self, now: Instant) -> Vec<Timer> {
        let mut expired = Vec::new();
        while let Some(&(deadline, timer)) = self.timers.first()
            && deadline <= now
        {
            self.timers.pop_first();
            self.deadlines.remove(&timer);
            expired.push(timer);
        }
        expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timers_end_waits_in_the_order_of_their_deadlines_and_a_canceled_one_never_does() {
        let mut waits = EventLoop::new().unwrap();
        let now = Instant::now();
        let later = waits.at(now + Duration::from_millis(30));
        let soon = waits.at(now + Duration::from_millis(10));
        let canceled = waits.at(now + Duration::from_millis(5));
        assert!(waits.cancel(canceled));
        assert!(!waits.cancel(canceled));
        assert_eq!(waits.next_deadline(), Some(now + Duration::from_millis(10)));
        let woke = waits.wait(&mut [], None).unwrap();
        assert_eq!(woke.timers, [soon]);
        assert!(Instant::now() >= now + Duration::from_millis(10));
        assert_eq!(waits.wait(&mut [], None).unwrap().timers, [later]);
        assert_eq!(waits.next_deadline(), None);
        assert!(!waits.cancel(later));
    }

    #[test]
    fn a_timer_under_a_millisecond_away_ends_the_wait_on_time() {
        let mut waits = EventLoop::new().unwrap();
        // Counted in whole milliseconds, twenty waits of 100 microseconds
        // would take at least 20 ms.
        let mut twenty = || {
            let started = Instant::now();
            for _ in 0..20 {
                let deadline = Instant::now() + Duration::from_micros(100);
                let timer = waits.at(deadline);
                assert_eq!(waits.wait(&mut [], None).unwrap().timers, [timer]);
                assert!(Instant::now() >= deadline);
            }
            started.elapsed()
        };
        // A machine busy with other tests runs this thread late now and then,
        // so the fastest of ten tries counts.
        let fastest = (0..10).map(|_| twenty()).min().unwrap();
        assert!(fastest < Duration::from_millis(16), "took {fastest:?}");
    }

    #[test]
    fn timers_whose_deadlines_passed_all_end_the_next_wait_at_once() {
        let mut waits = EventLoop::new().unwrap();
        let past = Instant::now();
        let first = waits.at(past);
        let second = waits.at(past);
        let woke = waits.wait(&mut [], None).unwrap();
        assert_eq!((woke.timers, woke.woken), (vec![first, second], false));
    }

    #[test]
    fn another_thread_wakes_the_loop_and_many_wakes_end_one_wait() {
        let mut waits = EventLoop::new().unwrap();
        let waker = waits.waker();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            waker.wake();
            waker
        });
        assert!(waits.wait(&mut [], None).unwrap().woken);
        let waker = thread.join().unwrap();
        // More than the pipe holds: none of them waits, and the one
        // wait after them answers them all.
        for _ in 0..100_000 {
            waker.wake();
        }
        assert!(waits.wait(&mut [], None).unwrap().woken);
        let until = Some(Instant::now() + Duration::from_millis(10));
        assert_eq!(waits.wait(&mut [], until).unwrap(), Woke::default());
    }

    #[test]
    fn the_list_of_descriptors_keeps_its_room_between_waits() {
        let mut waits = EventLoop::new().unwrap();
        let (read, write) = sysapi::fd::pipe().unwrap();
        let soon = || Some(Instant::now() + Duration::from_millis(1));
        let mut sources = [Source::read(read.as_fd()), Source::read_write(write.as_fd())];
        waits.wait(&mut sources, soon()).unwrap();
        let room = waits.fds.capacity();
        assert!(room >= 4 && waits.fds.is_empty());
        waits.wait(&mut sources, soon()).unwrap();
        assert_eq!(waits.fds.capacity(), room);
    }

    #[test]
    fn a_source_says_whether_it_can_be_read_or_written() {
        let mut waits = EventLoop::new().unwrap();
        let (read, write) = sysapi::fd::pipe().unwrap();
        let soon = Some(Instant::now() + Duration::from_millis(5));
        let mut sources = [Source::read(read.as_fd()), Source::read_write(write.as_fd())];
        waits.wait(&mut sources, soon).unwrap();
        assert!(!sources[0].readable() && sources[1].writable());
        sysapi::fd::write(&write, b"x").unwrap();
        let mut sources = [Source::read(read.as_fd())];
        waits.wait(&mut sources, None).unwrap();
        assert!(sources[0].readable());
        // One that is waited for to be written is not one to read.
        let (near, mut far) = std::os::unix::net::UnixStream::pair().unwrap();
        std::io::Write::write_all(&mut far, b"x").unwrap();
        let mut sources = [Source::write(near.as_fd())];
        waits.wait(&mut sources, None).unwrap();
        assert!(sources[0].writable() && !sources[0].readable());
        // An end that closed is readable: the read says so.
        drop(write);
        let mut bytes = [0; 1];
        sysapi::fd::read(&read, &mut bytes).unwrap();
        let mut sources = [Source::read(read.as_fd())];
        waits.wait(&mut sources, None).unwrap();
        assert!(sources[0].readable());
        assert_eq!(sysapi::fd::read(&read, &mut bytes).unwrap(), 0);
    }

    /// A platform whose descriptor is a pipe's end, and which holds
    /// events while `holds`.
    struct Piped {
        read: OwnedFd,
        holds: bool,
        readies: Vec<(bool, bool)>,
    }

    impl Platform for Piped {
        fn prepare(&mut self) -> Result<Interest, PlatformError> {
            Ok(if self.holds { Interest::Nothing } else { Interest::Read })
        }
        fn fd(&self) -> Option<BorrowedFd<'_>> {
            Some(self.read.as_fd())
        }
        fn deadline(&self) -> Option<Instant> {
            None
        }
        fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
            self.readies.push((readable, writable));
            Ok(())
        }
        fn events(&mut self) -> Vec<crate::Event> {
            Vec::new()
        }
        fn open(&mut self, _: &crate::WindowOptions) -> Result<crate::WindowId, PlatformError> {
            Err(PlatformError::Gone)
        }
        fn close(&mut self, _: crate::WindowId) {}
        fn set_title(&mut self, _: crate::WindowId, _: &str) -> Result<(), PlatformError> {
            Ok(())
        }
        fn set_cursor(
            &mut self,
            _: crate::WindowId,
            _: crate::CursorShape,
        ) -> Result<(), PlatformError> {
            Ok(())
        }
        fn present(
            &mut self,
            _: crate::WindowId,
            _: &crate::Frame<'_>,
        ) -> Result<bool, PlatformError> {
            Ok(false)
        }
        fn access(
            &mut self,
            _: crate::WindowId,
            _: accesskit::TreeUpdate,
        ) -> Result<(), PlatformError> {
            Ok(())
        }
        fn presenter(&mut self) -> Result<Box<dyn crate::Presenter>, PlatformError> {
            Err(PlatformError::PresenterTaken)
        }
    }

    #[test]
    fn a_platform_that_does_not_implement_resize_lacks_a_request_for_a_size() {
        let (read, _write) = sysapi::fd::pipe().unwrap();
        let mut platform = Piped { read, holds: false, readies: Vec::new() };
        let asked = platform.resize(crate::WindowId(1), crate::Size { width: 10, height: 10 });
        let Err(PlatformError::Lacks(what)) = asked else { panic!("{asked:?}") };
        assert_eq!(what, "a request for a window's size");
    }

    #[test]
    fn a_platform_is_waited_for_unless_it_holds_events_already() {
        let mut waits = EventLoop::new().unwrap();
        let (read, write) = sysapi::fd::pipe().unwrap();
        let mut platform = Piped { read, holds: true, readies: Vec::new() };
        // It holds events: the loop does not sleep, though nothing comes.
        let started = Instant::now();
        waits.wait_with(&mut platform, &mut []).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(platform.readies, [(false, false)]);
        // It holds none: the loop sleeps until its descriptor is ready.
        platform.holds = false;
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            sysapi::fd::write(&write, b"x").unwrap();
            write
        });
        waits.wait_with(&mut platform, &mut []).unwrap();
        drop(thread.join().unwrap());
        assert_eq!(platform.readies[1], (true, false));
    }
}
