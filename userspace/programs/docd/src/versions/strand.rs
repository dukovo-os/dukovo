// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work that is done in its order, one piece after the other, by a thread
//! that is there as long as there is some.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::process::thread;
use crate::report::report;

type Work = Box<dyn FnOnce() + Send>;

/// The work that waits, and whether a thread is at it.
#[derive(Clone, Default)]
pub struct Strand(Arc<Mutex<(VecDeque<Work>, bool)>>);

impl Strand {
    fn waits(&self) -> MutexGuard<'_, (VecDeque<Work>, bool)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does `work` once all that came before is done.
    pub fn run(&self, work: impl FnOnce() + Send + 'static) {
        let mut waits = self.waits();
        waits.0.push_back(Box::new(work));
        if std::mem::replace(&mut waits.1, true) {
            return;
        }
        drop(waits);
        let strand = self.clone();
        if let Err(why) = thread("versions", move || strand.work()) {
            report(&format!("there is no thread, so this one does it: {why}"));
            self.work();
        }
    }

    fn work(&self) {
        loop {
            let mut waits = self.waits();
            let Some(work) = waits.0.pop_front() else {
                waits.1 = false;
                return;
            };
            drop(waits);
            // What fails in this is told by the thread itself, and is not to
            // hold up what comes after it.
            let _ = catch_unwind(AssertUnwindSafe(work));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};

    use super::Strand;

    #[test]
    fn work_is_done_in_its_order() {
        let (strand, done) = (Strand::default(), Arc::new(Mutex::new(Vec::new())));
        for number in 0..100 {
            let done = done.clone();
            strand.run(move || done.lock().unwrap().push(number));
        }
        let (last, is_last) = channel();
        strand.run(move || last.send(()).unwrap());
        is_last.recv().unwrap();
        assert_eq!(*done.lock().unwrap(), (0..100).collect::<Vec<_>>());
    }

    #[test]
    fn work_that_fails_holds_up_no_other() {
        let strand = Strand::default();
        strand.run(|| panic!("this is what the test wants"));
        let (last, is_last) = channel();
        strand.run(move || last.send(()).unwrap());
        is_last.recv().unwrap();
    }
}
