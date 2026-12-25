// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The answers that wait for a program to read them. The service puts them
//! there and goes on; a thread of the connection's writes them. So a
//! program that reads slowly, or not at all, keeps nobody waiting, and one
//! that lets too much lie is let go.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use file_work::lines::{self, LINE_MAX};
use serde::Serialize;

/// How many bytes wait at the most. The largest answer that is given at
/// once, a list of what a job left out, has a quarter of them.
const WAITING_MAX: usize = 32 << 20;

/// What a line costs beside its bytes: many short ones take room too.
const EACH: usize = 64;

/// How many wait at the most before whoever can wait does.
const FULL: usize = 2 * LINE_MAX;

/// The answers for one connection.
#[derive(Debug, Default)]
pub struct Outbox {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct Waiting {
    lines: VecDeque<Vec<u8>>,
    bytes: usize,
    /// Whether nothing more is put there.
    finished: bool,
    /// Whether nobody writes any more.
    closed: bool,
}

impl Outbox {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        // Nothing that holds the lock can fail half way.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `said` there. False when the connection is over, as it is for
    /// one with too much waiting.
    pub fn put(&self, said: &impl Serialize) -> bool {
        let waiting = self.waiting();
        self.put_in(waiting, said)
    }

    /// Does so once there is room, for a list that is read as it is sent.
    pub fn put_in_turn(&self, said: &impl Serialize) -> bool {
        let is_full = |waiting: &mut Waiting| waiting.bytes > FULL && !waiting.closed;
        let waiting = self.changed.wait_while(self.waiting(), is_full);
        self.put_in(waiting.unwrap_or_else(PoisonError::into_inner), said)
    }

    fn put_in(&self, mut waiting: MutexGuard<'_, Waiting>, said: &impl Serialize) -> bool {
        let mut line = Vec::new();
        // Each answer is made to fit a line.
        let is_line = lines::write(&mut line, said).is_ok();
        waiting.closed |= !is_line || waiting.bytes + line.len() + EACH > WAITING_MAX;
        if waiting.closed || waiting.finished {
            self.changed.notify_all();
            return false;
        }
        waiting.bytes += line.len() + EACH;
        waiting.lines.push_back(line);
        self.changed.notify_all();
        true
    }

    /// Has the writer end once all that waits is written.
    pub fn finish(&self) {
        self.waiting().finished = true;
        self.changed.notify_all();
    }

    /// Has it end now.
    pub fn close(&self) {
        self.waiting().closed = true;
        self.changed.notify_all();
    }

    /// Writes what is put there to `to`, until there is no more to come or
    /// nobody reads it.
    pub fn write_to(&self, mut to: impl Write) {
        while let Some(line) = self.next() {
            if to.write_all(&line).is_err() {
                break;
            }
            // It counts until it is gone, or a program that reads nothing
            // would have one more line of it.
            self.waiting().bytes -= line.len() + EACH;
            self.changed.notify_all();
        }
        self.close();
    }

    fn next(&self) -> Option<Vec<u8>> {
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
    use std::io::Read;
    use std::sync::Arc;
    use std::thread;

    use super::{EACH, FULL, Outbox, WAITING_MAX};

    #[test]
    fn what_is_put_there_is_written_in_turn_and_to_the_end() {
        let outbox = Arc::new(Outbox::default());
        let (mut from, to) = std::io::pipe().unwrap();
        let writer = thread::spawn({
            let outbox = outbox.clone();
            move || outbox.write_to(to)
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
        let (_from, to) = std::io::pipe().unwrap();
        thread::spawn({
            let outbox = outbox.clone();
            move || outbox.write_to(to)
        });
        let large = "x".repeat(1_000_000);
        let puts = (0..).take_while(|_| outbox.put(&large)).count();
        assert_eq!(puts, WAITING_MAX / (large.len() + 3 + EACH));
        assert!(!outbox.put_in_turn(&1), "it does not wait for a reader who is gone");
    }
}
