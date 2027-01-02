// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The answers that wait for a program to read them. The service puts them
//! there and goes on; a thread of the connection's writes them. So a
//! program that reads slowly, or not at all, keeps nobody waiting, and one
//! that lets too much lie is let go.

use std::collections::VecDeque;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use file_work::lines::{self, LINE_MAX};
use file_work::wire::{self, BESIDE_MAX};
use serde::Serialize;

/// How many bytes wait at the most. The largest answer that is given at
/// once, a list of what a job left out, has a quarter of them.
const WAITING_MAX: usize = 32 << 20;

/// What a line costs beside its bytes: many short ones take room too.
const EACH: usize = 64;

/// How many wait at the most before whoever can wait does.
const FULL: usize = 2 * LINE_MAX;

/// How many descriptors wait at the most: this program has only so many for
/// all connections.
const BESIDE_WAITING_MAX: usize = 2 * BESIDE_MAX;

/// The answers for one connection.
#[derive(Debug, Default)]
pub struct Outbox {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct Waiting {
    lines: VecDeque<Line>,
    bytes: usize,
    /// How many descriptors are beside them.
    beside: usize,
    /// Whether nothing more is put there.
    finished: bool,
    /// Whether nobody writes any more.
    closed: bool,
}

#[derive(Debug)]
struct Line {
    bytes: Vec<u8>,
    beside: Vec<OwnedFd>,
}

impl Outbox {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        // Nothing that holds the lock can fail half way.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `said` there. False when the connection is over, as it is for
    /// one with too much waiting.
    pub fn put(&self, said: &impl Serialize) -> bool {
        self.put_with(said, Vec::new())
    }

    /// Puts `said` there with `beside`, the descriptors it names. They are
    /// closed once they are sent, or the connection is over.
    pub fn put_with(&self, said: &impl Serialize, beside: Vec<OwnedFd>) -> bool {
        self.put_in(self.waiting(), said, beside)
    }

    /// Does so once there is room, for a list that is read as it is sent.
    pub fn put_in_turn(&self, said: &impl Serialize) -> bool {
        self.put_in_turn_with(said, Vec::new())
    }

    /// Puts `said` there with `beside` once there is room for both.
    pub fn put_in_turn_with(&self, said: &impl Serialize, beside: Vec<OwnedFd>) -> bool {
        let is_full = |waiting: &mut Waiting| {
            let is_full = waiting.bytes > FULL
                || waiting.beside > 0 && waiting.beside + beside.len() > BESIDE_WAITING_MAX;
            is_full && !waiting.closed
        };
        let waiting = self.changed.wait_while(self.waiting(), is_full);
        self.put_in(waiting.unwrap_or_else(PoisonError::into_inner), said, beside)
    }

    fn put_in(
        &self,
        mut waiting: MutexGuard<'_, Waiting>,
        said: &impl Serialize,
        beside: Vec<OwnedFd>,
    ) -> bool {
        let mut bytes = Vec::new();
        // Each answer is made to fit a line.
        let is_line = lines::write(&mut bytes, said).is_ok();
        waiting.closed |= !is_line
            || waiting.bytes + bytes.len() + EACH > WAITING_MAX
            || waiting.beside + beside.len() > BESIDE_WAITING_MAX;
        if waiting.closed || waiting.finished {
            self.changed.notify_all();
            return false;
        }
        waiting.bytes += bytes.len() + EACH;
        waiting.beside += beside.len();
        waiting.lines.push_back(Line { bytes, beside });
        self.changed.notify_all();
        true
    }

    /// Has the writer end once all that waits is written. Says whether
    /// anything does.
    pub fn finish(&self) -> bool {
        let mut waiting = self.waiting();
        waiting.finished = true;
        self.changed.notify_all();
        !waiting.closed && waiting.bytes > 0
    }

    /// Has it end now.
    pub fn close(&self) {
        let mut waiting = self.waiting();
        waiting.closed = true;
        // Nobody is to wait for the end of a program that reads nothing.
        waiting.lines.clear();
        self.changed.notify_all();
    }

    /// Whether nobody reads what is put there any more.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.waiting().closed
    }

    /// Writes what is put there to `to`, until there is no more to come or
    /// nobody reads it.
    pub fn write_to(&self, to: &UnixStream) {
        while let Some(Line { bytes, beside }) = self.next() {
            let descriptors: Vec<_> = beside.iter().map(AsFd::as_fd).collect();
            if wire::send(to, &bytes, &descriptors).is_err() {
                break;
            }
            // It counts until it is gone, or a program that reads nothing
            // would have one more line of it.
            let mut waiting = self.waiting();
            waiting.bytes -= bytes.len() + EACH;
            waiting.beside -= beside.len();
            self.changed.notify_all();
        }
        self.close();
    }

    fn next(&self) -> Option<Line> {
        let is_idle = |waiting: &mut Waiting| {
            waiting.lines.is_empty() && !waiting.finished && !waiting.closed
        };
        let waiting = self.changed.wait_while(self.waiting(), is_idle);
        let mut waiting = waiting.unwrap_or_else(PoisonError::into_inner);
        if waiting.closed { None } else { waiting.lines.pop_front() }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::thread;

    use super::{BESIDE_WAITING_MAX, EACH, FULL, Outbox, WAITING_MAX};

    #[test]
    fn what_is_put_there_is_written_in_turn_and_to_the_end() {
        let outbox = Arc::new(Outbox::default());
        let (mut from, to) = UnixStream::pair().unwrap();
        let writer = thread::spawn({
            let outbox = outbox.clone();
            move || outbox.write_to(&to)
        });
        let large = "x".repeat(100_000);
        let reader = thread::spawn(move || {
            let mut read = String::new();
            from.read_to_string(&mut read).unwrap();
            read.lines().count()
        });
        for _ in 0..3 * FULL / large.len() {
            assert!(outbox.put_in_turn(&large));
        }
        outbox.finish();
        assert!(!outbox.put(&large));
        writer.join().unwrap();
        assert_eq!(reader.join().unwrap(), 3 * FULL / large.len());
    }

    #[test]
    fn who_does_not_read_is_let_go_and_keeps_nobody_waiting() {
        let outbox = Arc::new(Outbox::default());
        let (_from, to) = UnixStream::pair().unwrap();
        thread::spawn({
            let outbox = outbox.clone();
            move || outbox.write_to(&to)
        });
        let large = "x".repeat(1_000_000);
        let puts = (0..).take_while(|_| outbox.put(&large)).count();
        assert_eq!(puts, WAITING_MAX / (large.len() + 3 + EACH));
        assert!(!outbox.put_in_turn(&1), "it does not wait for a reader who is gone");
    }

    #[test]
    fn descriptors_are_closed_once_they_are_sent_or_nobody_takes_them() {
        let outbox = Outbox::default();
        let (mut held, to) = io::pipe().unwrap();
        assert!(outbox.put_with(&1, vec![to.into()]));
        let (from, sends) = UnixStream::pair().unwrap();
        outbox.finish();
        outbox.write_to(&sends);
        drop(from);
        assert_eq!(held.read(&mut [0]).unwrap(), 0, "nobody has the other end");

        let outbox = Outbox::default();
        let (mut held, to) = io::pipe().unwrap();
        let one_more = || outbox.put_with(&1, vec![to.try_clone().unwrap().into()]);
        assert_eq!((0..).take_while(|_| one_more()).count(), BESIDE_WAITING_MAX);
        outbox.close();
        drop(to);
        assert_eq!(held.read(&mut [0]).unwrap(), 0, "nor has the outbox");
    }
}
