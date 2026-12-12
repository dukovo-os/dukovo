// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work that borrows from its caller's stack, run by threads the caller
//! did not make while the caller waits.
//!
//! [`std::thread::scope`] runs borrowing work on threads it makes for the
//! purpose. A thread pool keeps its threads, so its queue holds jobs that
//! borrow nothing (`'static`); a parallel loop over a slice, or the pieces
//! of a frame drawn from a scene the caller owns, borrows. [`scope`] joins
//! the two: [`Scope::job`] turns a closure that borrows from the caller
//! into a [`Job`] that any thread may run, and `scope` returns only once
//! every job it made has run or has been taken back. A job still waiting
//! when the scope's body returns is taken back and dropped on the
//! caller's thread, so the caller never waits for a queue; a job running
//! then is waited for. So nothing a job borrows is used after `scope`
//! returns, which is what lets a `Job` be `'static`.
//!
//! A job that panics passes its panic to `scope`'s caller once every job
//! has ended, as a scoped thread's panic does. A job forgotten in a queue
//! that never runs costs nothing: the scope takes it back.

use std::any::Any;
use std::cell::RefCell;
use std::fmt;
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

type Work = Box<dyn FnOnce() + Send + 'static>;
type Panic = Box<dyn Any + Send + 'static>;

/// Where one job is.
enum State {
    Waiting(Work),
    Running,
    /// It ran, or was taken back; with its panic, if it panicked.
    Ended(Option<Panic>),
}

struct Slot {
    state: Mutex<State>,
    ended: Condvar,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing panics while the lock is held: the work runs outside it.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Makes [`Job`]s that borrow from the caller of [`scope`] for as long as
/// the call lasts (`'env`).
pub struct Scope<'env> {
    slots: RefCell<Vec<Arc<Slot>>>,
    // Invariant in 'env, as std::thread::Scope is: a scope may not be
    // passed where a longer-lived one is expected.
    env: PhantomData<&'env mut &'env ()>,
}

/// A job made by [`Scope::job`]: any thread may run it, once. Dropped
/// unrun, it does nothing; its scope drops its work.
pub struct Job {
    slot: Arc<Slot>,
}

/// Runs `body` with a [`Scope`], then waits until every job it made has
/// run or has been taken back, and returns what `body` returned.
///
/// # Panics
///
/// Again with the panic of `body`, or else of the first job that
/// panicked, once every job has ended.
pub fn scope<'env, R>(body: impl FnOnce(&Scope<'env>) -> R) -> R {
    let scope = Scope { slots: RefCell::new(Vec::new()), env: PhantomData };
    let result = panic::catch_unwind(AssertUnwindSafe(|| body(&scope)));
    // This runs even when the body panicked: the panic is passed on only
    // once no job can touch what the body's caller owns.
    let job_panic = scope.end();
    match (result, job_panic) {
        (Err(panic), _) | (Ok(_), Some(panic)) => panic::resume_unwind(panic),
        (Ok(value), None) => value,
    }
}

impl<'env> Scope<'env> {
    /// A job that runs `work`, which may borrow anything that outlives the
    /// call to [`scope`].
    pub fn job<F: FnOnce() + Send + 'env>(&self, work: F) -> Job {
        let work: Box<dyn FnOnce() + Send + 'env> = Box::new(work);
        // SAFETY: only the lifetime bound changes, which has no effect on
        // the box's layout. The box is used only before `scope` returns:
        // `end` runs on every path out of `scope`, including a panic of
        // the body, and neither returns nor unwinds before each slot's
        // work has been run
        // (by `Job::run`, which drops it there) or taken out and dropped
        // by `end` itself. Each slot is in `slots` from the moment it is
        // made, and a `Job` that outlives the scope finds its slot ended
        // and runs nothing. What the work borrows outlives 'env, and
        // 'env outlives the call to `scope`.
        let work = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'env>, Work>(work) };
        let slot =
            Arc::new(Slot { state: Mutex::new(State::Waiting(work)), ended: Condvar::new() });
        self.slots.borrow_mut().push(Arc::clone(&slot));
        Job { slot }
    }

    /// Takes back every job still waiting and waits for every job
    /// running; returns the first panic of a job.
    ///
    /// Nothing in it unwinds, so every slot has ended before `end`
    /// returns: the other jobs' panics are dropped only after the loop,
    /// each caught, since a panic's payload may itself panic as it drops.
    fn end(&self) -> Option<Panic> {
        let mut first_panic = None;
        let mut other_panics = Vec::new();
        for slot in self.slots.take() {
            let mut state = slot.lock();
            while matches!(*state, State::Running) {
                state = slot.ended.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
            let panic = match std::mem::replace(&mut *state, State::Ended(None)) {
                State::Waiting(work) => {
                    drop(state);
                    // What the work holds may panic as it drops.
                    panic::catch_unwind(AssertUnwindSafe(move || drop(work))).err()
                }
                State::Ended(panic) => panic,
                State::Running => None,
            };
            match panic {
                Some(panic) if first_panic.is_none() => first_panic = Some(panic),
                Some(panic) => other_panics.push(panic),
                None => {}
            }
        }
        for panic in other_panics {
            // A payload that panics as it drops would otherwise unwind
            // through the first panic's: forgetting the second payload
            // costs its memory, where unwinding twice aborts.
            if let Err(again) = panic::catch_unwind(AssertUnwindSafe(move || drop(panic))) {
                std::mem::forget(again);
            }
        }
        first_panic
    }
}

impl Job {
    /// Runs the job's work, unless its scope took it back; returns
    /// whether it ran. A panic of the work is caught and goes to the
    /// scope's caller.
    pub fn run(self) -> bool {
        let work = {
            let mut state = self.slot.lock();
            match std::mem::replace(&mut *state, State::Running) {
                State::Waiting(work) => work,
                other => {
                    *state = other;
                    return false;
                }
            }
        };
        let panic = panic::catch_unwind(AssertUnwindSafe(work)).err();
        *self.slot.lock() = State::Ended(panic);
        self.slot.ended.notify_all();
        true
    }
}

impl fmt::Debug for Scope<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scope").field("jobs", &self.slots.borrow().len()).finish()
    }
}

impl fmt::Debug for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Job").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::{Job, scope};

    #[test]
    fn jobs_run_elsewhere_borrow_from_the_caller() {
        let numbers: Vec<u64> = (1..=100).collect();
        let total = AtomicUsize::new(0);
        let (send, receive) = mpsc::channel::<Job>();
        let runner =
            thread::spawn(move || receive.into_iter().map(Job::run).filter(|ran| *ran).count());
        scope(|scope| {
            for chunk in numbers.chunks(10) {
                let total = &total;
                let job = scope.job(move || {
                    let sum: u64 = chunk.iter().sum();
                    total.fetch_add(usize::try_from(sum).unwrap(), Ordering::Relaxed);
                });
                send.send(job).unwrap();
            }
            // The scope waits for the jobs the runner has taken.
            while total.load(Ordering::Relaxed) < 5050 {
                thread::yield_now();
            }
        });
        drop(send);
        assert_eq!(total.into_inner(), 5050);
        assert_eq!(runner.join().unwrap(), 10);
    }

    #[test]
    fn a_job_still_waiting_is_taken_back_and_never_runs() {
        let ran = AtomicUsize::new(0);
        let waiting = scope(|scope| {
            scope.job(|| {
                ran.fetch_add(1, Ordering::Relaxed);
            })
        });
        assert!(!waiting.run());
        assert_eq!(ran.into_inner(), 0);
    }

    #[test]
    fn the_scope_waits_for_a_job_running() {
        let done = AtomicUsize::new(0);
        let (started_send, started) = mpsc::channel();
        let (send, receive) = mpsc::channel::<Job>();
        let runner = thread::spawn(move || {
            for job in receive {
                job.run();
            }
        });
        scope(|scope| {
            let done = &done;
            let job = scope.job(move || {
                started_send.send(()).unwrap();
                thread::sleep(Duration::from_millis(50));
                done.store(1, Ordering::Relaxed);
            });
            send.send(job).unwrap();
            started.recv().unwrap();
        });
        assert_eq!(done.load(Ordering::Relaxed), 1);
        drop(send);
        runner.join().unwrap();
    }

    #[test]
    fn a_job_panic_reaches_the_caller() {
        let caught = std::panic::catch_unwind(|| {
            scope(|scope| {
                let job = scope.job(|| panic!("piece 3 failed"));
                thread::spawn(move || job.run()).join().unwrap();
            });
        });
        let panic = caught.unwrap_err();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"piece 3 failed"));
    }

    /// A panic payload whose own drop panics.
    struct LoudPayload;

    impl Drop for LoudPayload {
        fn drop(&mut self) {
            panic!("a payload that panics as it drops");
        }
    }

    #[test]
    fn a_second_panic_that_panics_as_it_drops_leaves_no_job_behind() {
        let mut late = None;
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let borrowed = 7_u64;
            scope(|scope| {
                let first = scope.job(|| panic!("the first job failed"));
                assert!(thread::spawn(move || first.run()).join().unwrap());
                let second = scope.job(|| std::panic::panic_any(LoudPayload));
                assert!(thread::spawn(move || second.run()).join().unwrap());
                // Taken back by the scope, so it must never run once the
                // scope has ended, however the scope ends.
                late = Some(scope.job(move || assert_eq!(borrowed, 7)));
            });
        }));
        let panic = caught.unwrap_err();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"the first job failed"));
        assert!(!late.take().unwrap().run());
    }
}
