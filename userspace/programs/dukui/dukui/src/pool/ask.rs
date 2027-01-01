// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work that a widget asks the CPU pool for and takes when it is ready: a
//! chart's reduction, a picture made of the app's data.
//!
//! The widget holds the [`Ask`], and answers `AnyWidget::due` with zero while
//! [`Ask::is_ready`], so that the loop, which the work wakes as it ends, has
//! it `tick` and take the answer. An ask that is dropped is taken back: work
//! still queued is never done, and the answer of work under way is lost.
//!
//! A widget that never gets its answer has a job that waits for the pool:
//! the inspector shows how many do.

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use dukui_platform::Waker;

use super::{JobId, pools};
use crate::Priority;

thread_local! {
    /// How many asks of this thread have no answer taken yet.
    static WAITING: Cell<usize> = const { Cell::new(0) };
}

/// How many answers the widgets of this thread wait for, which a test's
/// driver waits for with them.
pub(crate) fn waiting() -> usize {
    WAITING.get()
}

/// Work asked of the CPU pool.
pub(crate) struct Ask<T> {
    answer: Arc<Mutex<Option<T>>>,
    job: Option<JobId>,
    /// It is counted on the thread that made it, so it stays there.
    _here: PhantomData<*const ()>,
}

impl<T: Send + 'static> Ask<T> {
    /// Has the pool do `work` at `priority`, and wakes the loop of `waker`
    /// when it is done. Without a waker nothing would come back for the
    /// answer, so the work is done here at once.
    pub(crate) fn start(
        priority: Priority,
        waker: Option<Waker>,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Ask<T> {
        WAITING.set(WAITING.get() + 1);
        let answer = Arc::new(Mutex::new(None));
        let Some(waker) = waker else {
            *answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(work());
            return Ask { answer, job: None, _here: PhantomData };
        };
        let to = Arc::downgrade(&answer);
        let job = move || {
            // No one is left to hear the answer of an ask that was dropped.
            if to.strong_count() == 0 {
                return;
            }
            let done = work();
            if let Some(answer) = to.upgrade() {
                *answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(done);
                waker.wake();
            }
        };
        let job = pools().cpu.push(priority, (), false, Box::new(job));
        Ask { answer, job: Some(job), _here: PhantomData }
    }

    /// Whether the answer is there.
    pub(crate) fn is_ready(&self) -> bool {
        self.answer.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// The answer, once it is there.
    pub(crate) fn take(&self) -> Option<T> {
        self.answer.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl<T> Drop for Ask<T> {
    fn drop(&mut self) {
        WAITING.set(WAITING.get().saturating_sub(1));
        if let Some(job) = self.job {
            pools().cpu.withdraw(&[job]);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use dukui_platform::EventLoop;

    use super::{Ask, waiting};
    use crate::Priority;

    #[test]
    fn work_without_a_loop_to_wake_is_done_at_once() {
        let ask = Ask::start(Priority::UserInitiated, None, || 6 * 7);
        assert_eq!((ask.is_ready(), waiting()), (true, 1));
        assert_eq!(ask.take(), Some(42));
        assert_eq!(ask.take(), None);
        drop(ask);
        assert_eq!(waiting(), 0);
    }

    #[test]
    fn work_on_the_pool_wakes_the_loop_when_its_answer_is_there() {
        let mut events = EventLoop::new().expect("an event loop");
        let until = Instant::now() + Duration::from_secs(30);
        let ask = Ask::start(Priority::UserInitiated, Some(events.waker()), || "done");
        let woke = events.wait(&mut [], Some(until)).expect("the loop waits");
        assert!(woke.woken, "the pool wakes the loop");
        assert_eq!(ask.take(), Some("done"));
    }
}
