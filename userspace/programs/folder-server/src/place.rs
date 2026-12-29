// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A place at work: the thread that its [`Files`] are called on, and the
//! calls that wait for it.
//!
//! The thread starts with the first call: a computer may share hundreds of
//! folders that nobody looks into.
//!
//! A call that finds the other side gone has waited [`ANSWER_MAX`] at the
//! most. Those that came behind it fail with it and do not each wait as
//! long again. The first that comes later tries anew.
//!
//! [`ANSWER_MAX`]: crate::ANSWER_MAX

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use crate::ahead::Ahead;
use crate::listing::Listings;
use crate::{Errno, Files, is_lost};

/// What is called on the place's thread.
pub(crate) struct Worker {
    pub(crate) files: Box<dyn Files>,
    pub(crate) listings: Listings,
    pub(crate) ahead: Ahead,
}

impl Worker {
    /// Reads of an open file ([`Files::read`]), and ahead.
    pub(crate) fn read(
        &mut self,
        node: u64,
        handle: u64,
        offset: u64,
        size: u32,
    ) -> Result<Vec<u8>, Errno> {
        self.ahead.read(&mut *self.files, node, handle, offset, size)
    }
}

/// A call: it answers the kernel, with the error it is given if it is not
/// to be made, and returns the error it ended with.
type Call = Box<dyn FnOnce(Result<&mut Worker, Errno>) -> Result<(), Errno> + Send>;

struct Queued {
    call: Call,
    /// Whether it is made even when the other side is gone, as it lets go
    /// of something.
    always: bool,
}

#[derive(Default)]
struct Queue {
    calls: VecDeque<Queued>,
    /// What the thread works with, until it is started.
    waiting: Option<Worker>,
    /// No more calls are taken, and the thread ends after these.
    ending: bool,
    ended: bool,
}

/// A place.
pub(crate) struct Place {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Place {
    /// The place of `files`, whose thread the first call starts.
    pub(crate) fn new(files: Box<dyn Files>) -> Arc<Place> {
        let worker = Worker { files, listings: Listings::default(), ahead: Ahead::default() };
        let queue = Queue { waiting: Some(worker), ..Queue::default() };
        Arc::new(Place { queue: Mutex::new(queue), changed: Condvar::new() })
    }

    /// Has the thread take what is in the queue: starts it if it was not.
    fn wake(self: &Arc<Place>) {
        let waiting = self.lock().waiting.take();
        if let Some(worker) = waiting {
            let its = self.clone();
            thread::spawn(move || {
                // Its calls would wait for good without it, so all of the
                // program ends, and what started it starts it again.
                let _guard = AbortOnPanic;
                its.run(worker);
            });
        }
        self.changed.notify_all();
    }

    /// Whether its thread was started.
    #[cfg(test)]
    pub(crate) fn is_at_work(&self) -> bool {
        self.lock().waiting.is_none()
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, mut worker: Worker) {
        loop {
            let done = if let Some(queued) = self.next(false) {
                (queued.call)(Ok(&mut worker))
            } else {
                // Nobody waits: time to read on.
                match worker.ahead.go_on(&mut *worker.files) {
                    Ok(true) => continue,
                    Ok(false) => match self.next(true) {
                        Some(queued) => (queued.call)(Ok(&mut worker)),
                        None => break,
                    },
                    Err(error) => Err(error),
                }
            };
            if let Err(error) = done
                && is_lost(error)
            {
                for behind in self.take_failing() {
                    let _ = (behind.call)(Err(error));
                }
            }
        }
        worker.files.end();
        self.lock().ended = true;
        self.changed.notify_all();
    }

    /// The next call, if there is one. With `waits` it is waited for, and
    /// there is none only once there will be none.
    fn next(&self, waits: bool) -> Option<Queued> {
        let mut queue = self.lock();
        loop {
            if let Some(queued) = queue.calls.pop_front() {
                return Some(queued);
            }
            if queue.ending || !waits {
                return None;
            }
            queue = self.changed.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Takes the calls that wait and may fail.
    fn take_failing(&self) -> VecDeque<Queued> {
        let mut queue = self.lock();
        let waiting = std::mem::take(&mut queue.calls);
        let (always, failing) = waiting.into_iter().partition(|queued: &Queued| queued.always);
        queue.calls = always;
        failing
    }

    /// Has `call` made after those that wait.
    pub(crate) fn call(
        self: &Arc<Place>,
        call: impl FnOnce(Result<&mut Worker, Errno>) -> Result<(), Errno> + Send + 'static,
    ) {
        self.add(Queued { call: Box::new(call), always: false });
    }

    /// [`Place::call`], for what lets go of something.
    pub(crate) fn always(self: &Arc<Place>, call: impl FnOnce(&mut Worker) + Send + 'static) {
        let call: Call = Box::new(|worker| worker.map(call));
        self.add(Queued { call, always: true });
    }

    fn add(self: &Arc<Place>, queued: Queued) {
        let mut queue = self.lock();
        if queue.ending {
            drop(queue);
            let _ = (queued.call)(Err(libc::ESTALE));
            return;
        }
        queue.calls.push_back(queued);
        drop(queue);
        self.wake();
    }

    /// Takes no more calls: those that wait fail, but for what they let go
    /// of, and the thread ends its files.
    pub(crate) fn end(self: &Arc<Place>) {
        self.lock().ending = true;
        for queued in self.take_failing() {
            let _ = (queued.call)(Err(libc::ESTALE));
        }
        self.wake();
    }

    /// Waits until its files have ended, or `until` has come.
    pub(crate) fn wait_ended(&self, until: Instant) {
        let mut queue = self.lock();
        while !queue.ended {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let waited = self.changed.wait_timeout(queue, left);
            queue = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

struct AbortOnPanic;

impl Drop for AbortOnPanic {
    fn drop(&mut self) {
        if thread::panicking() {
            std::process::abort();
        }
    }
}
