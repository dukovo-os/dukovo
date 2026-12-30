// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the UI thread waits: for its platform's connection, for the
//! other descriptors it reads, for a wake from another thread, and for
//! its next timer, all in one wait (section 38.1 of the design).
//!
//! On Dukovo and Linux that wait is one poll(2) (`polled`), and another
//! thread's wake is a byte in a pipe it reads. On macOS and Windows, where
//! an app is previewed, there is no descriptor to wait for: a platform
//! there wakes the loop through the [`Waker`] it was given, and the wait
//! is a parked thread's (`parked`). What the other thread has for the UI
//! thread goes by a channel of its own; a wake only says to look.
//!
//! A timer wakes the loop at its deadline, so it is never early, and late
//! only by how long the system takes to run the thread again.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::time::Instant;

use crate::{Interest, Platform, PlatformError};

#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "event_loop/parked.rs")]
#[cfg_attr(any(target_os = "linux", target_os = "radix"), path = "event_loop/polled.rs")]
mod waits;

use waits::Bell;
pub use waits::{Descriptor, Waker};

/// What the loop waits on for a platform, or for a presenter on the
/// render thread.
#[derive(Clone, Copy, Debug)]
pub enum Wait<'fd> {
    /// Its connection: this descriptor.
    For(Descriptor<'fd>),
    /// Nothing of its own: it wakes the loop through the [`Waker`] it was
    /// given, if it ever has something to say by itself.
    Waker,
}

/// A timer of the loop's, by the number it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timer(u64);

/// A descriptor the loop waits on beside the platform's, and what it
/// found of it.
#[derive(Debug)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "radix")),
    expect(dead_code, reason = "there is no descriptor to make one of")
)]
pub struct Source<'fd> {
    fd: Descriptor<'fd>,
    read: bool,
    write: bool,
    readable: bool,
    writable: bool,
}

impl<'fd> Source<'fd> {
    /// Waits for `fd` to be readable.
    pub fn read(fd: Descriptor<'fd>) -> Source<'fd> {
        Source { fd, read: true, write: false, readable: false, writable: false }
    }

    /// Waits for `fd` to be readable or writable.
    pub fn read_write(fd: Descriptor<'fd>) -> Source<'fd> {
        Source { fd, read: true, write: true, readable: false, writable: false }
    }

    /// Waits for `fd` to be writable, whatever there is to read.
    pub fn write(fd: Descriptor<'fd>) -> Source<'fd> {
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

/// The UI thread's loop: what wakes it, and its timers.
#[derive(Debug)]
pub struct EventLoop {
    bell: Bell,
    /// The timers, by deadline, and each one's deadline by its number.
    timers: BTreeSet<(Instant, Timer)>,
    deadlines: HashMap<Timer, Instant>,
    /// The number the next timer is given.
    next: u64,
}

impl EventLoop {
    /// A loop with no timers.
    ///
    /// # Errors
    ///
    /// When no descriptor is free for the wake-up pipe.
    pub fn new() -> io::Result<EventLoop> {
        Ok(EventLoop {
            bell: Bell::new()?,
            timers: BTreeSet::new(),
            deadlines: HashMap::new(),
            next: 0,
        })
    }

    /// What wakes the loop from another thread.
    pub fn waker(&self) -> Waker {
        self.bell.waker()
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
    /// When the system cannot wait on the sources. A signal is no failure:
    /// it ends the wait as if nothing came.
    pub fn wait(&mut self, sources: &mut [Source<'_>], until: Option<Instant>) -> io::Result<Woke> {
        self.poll(None, sources, until).map(|(woke, _)| woke)
    }

    /// Waits as [`EventLoop::wait`] does, for `platform` too: gets it
    /// ready, waits as its [`Platform::wait`] says and on `sources`, and
    /// has it read what came. A platform that holds events already is not waited
    /// for: the loop only looks at what else is ready.
    ///
    /// # Errors
    ///
    /// When the window server is gone, or the wait fails as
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
        let watched = match platform.wait() {
            Wait::For(fd) if interest != Interest::Nothing => Some((fd, interest)),
            Wait::For(_) | Wait::Waker => None,
        };
        let (woke, (readable, writable)) = self.poll(watched, sources, until)?;
        platform.ready(readable, writable)?;
        Ok(woke)
    }

    /// The one wait: for `first`, a platform's descriptor and what it is
    /// waited for, for `sources` and for a wake, until the earlier of the
    /// next timer and `until`. Returns how the wait ended, and whether
    /// `first` was readable and writable.
    fn poll(
        &mut self,
        first: Option<(Descriptor<'_>, Interest)>,
        sources: &mut [Source<'_>],
        until: Option<Instant>,
    ) -> io::Result<(Woke, (bool, bool))> {
        let deadline = match (self.next_deadline(), until) {
            (Some(timer), Some(until)) => Some(timer.min(until)),
            (timer, until) => timer.or(until),
        };
        let (woken, first) = self.bell.wait(first, sources, deadline)?;
        Ok((Woke { woken, timers: self.expired(Instant::now()) }, first))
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
        // Far enough off that a machine busy with other tests, which runs
        // this thread late, does not reach it before the first wait ends.
        let far = now + Duration::from_secs(3600);
        let later = waits.at(far);
        let soon = waits.at(now + Duration::from_millis(10));
        let canceled = waits.at(now + Duration::from_millis(5));
        assert!(waits.cancel(canceled));
        assert!(!waits.cancel(canceled));
        assert_eq!(waits.next_deadline(), Some(now + Duration::from_millis(10)));
        let woke = waits.wait(&mut [], None).unwrap();
        assert_eq!(woke.timers, [soon]);
        assert!(Instant::now() >= now + Duration::from_millis(10));
        assert!(!waits.cancel(soon));
        assert_eq!(waits.next_deadline(), Some(far));
        assert!(waits.cancel(later));
        assert_eq!(waits.next_deadline(), None);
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
}
