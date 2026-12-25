// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What other threads do that is to come to its end before the window's
//! process does: a program is still to go, a folder to be cleared away, or
//! a picture is half written into the project.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// How much is at work. Every clone counts the same.
#[derive(Clone, Default)]
pub struct AtWork(Arc<Count>);

#[derive(Default)]
struct Count {
    works: Mutex<usize>,
    less: Condvar,
}

/// One thing at work, until this is dropped.
pub struct Work(AtWork);

impl AtWork {
    /// One more thing is at work.
    pub fn begin(&self) -> Work {
        *self.0.works.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Work(self.clone())
    }

    /// Waits until nothing is, for `most` at the longest.
    pub fn wait(&self, most: Duration) {
        let works = self.0.works.lock().unwrap_or_else(PoisonError::into_inner);
        // What takes longer is left behind.
        let _ = self.0.less.wait_timeout_while(works, most, |works| *works > 0);
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        *self.0.0.works.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.0.0.less.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;

    #[test]
    fn all_that_is_at_work_is_waited_for_and_what_hangs_only_so_long() {
        let at_work = AtWork::default();
        at_work.wait(Duration::MAX);
        let (works, over) = ([at_work.begin(), at_work.begin()], AtomicUsize::new(0));
        thread::scope(|scope| {
            scope.spawn(|| {
                for work in works {
                    thread::sleep(Duration::from_millis(5));
                    over.fetch_add(1, Ordering::Relaxed);
                    drop(work);
                }
            });
            at_work.wait(Duration::from_secs(60));
            assert_eq!(over.load(Ordering::Relaxed), 2);
        });
        let _hangs = at_work.begin();
        at_work.wait(Duration::from_millis(1));
    }
}
