// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ages of the chains that live: how long the runtime keeps the marks
//! of what is gone, which a chain that met it may still hold a copy of.
//!
//! A chain enters its age as it begins and leaves as it is dropped, which
//! a task's may be on another thread.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Which of two chains began first: the lower.
pub(crate) type ChainAge = u64;

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The age of a chain that begins now, which no other has.
pub(super) fn next_age() -> ChainAge {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The age no chain has reached yet: every chain so far is older.
pub(crate) fn age_now() -> ChainAge {
    NEXT.load(Ordering::Relaxed)
}

/// How many living chains have each age.
#[derive(Debug, Default)]
struct Ages(Mutex<BTreeMap<ChainAge, usize>>);

impl Ages {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<ChainAge, usize>> {
        // A count is whole before and after each change of it.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(&self, age: ChainAge) {
        *self.lock().entry(age).or_default() += 1;
    }

    fn leave(&self, age: ChainAge) {
        let mut ages = self.lock();
        if let Some(count) = ages.get_mut(&age) {
            *count -= 1;
            if *count == 0 {
                ages.remove(&age);
            }
        }
    }
}

thread_local! {
    /// The ages of the chains begun on this thread, the app's own.
    static AGES: Arc<Ages> = Arc::default();
}

/// A living chain's place among the ages.
#[derive(Debug)]
pub(super) struct Life {
    ages: Arc<Ages>,
    age: ChainAge,
}

impl Life {
    /// The life of a chain of the age `age`.
    pub(super) fn of(age: ChainAge) -> Life {
        let ages = AGES.with(Arc::clone);
        ages.enter(age);
        Life { ages, age }
    }

    /// The chain holds what one of the age `age` may have met.
    pub(super) fn reach_back(&mut self, age: ChainAge) {
        if age < self.age {
            self.ages.enter(age);
            self.ages.leave(std::mem::replace(&mut self.age, age));
        }
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        self.ages.leave(self.age);
    }
}

/// The age of the oldest chain that lives, or the age of none yet.
pub(crate) fn oldest_living() -> ChainAge {
    AGES.with(|ages| ages.lock().keys().next().copied()).unwrap_or_else(age_now)
}

#[cfg(test)]
mod tests {
    use super::{Life, next_age, oldest_living};

    #[test]
    fn the_oldest_living_chain_is_as_old_as_what_it_holds() {
        let (first, second) = (next_age(), next_age());
        let mut later = Life::of(second);
        assert_eq!(oldest_living(), second);
        later.reach_back(first);
        assert_eq!(oldest_living(), first);
        // One as old, which a task drops on a thread of its own.
        let other = Life::of(first);
        drop(later);
        assert_eq!(oldest_living(), first);
        std::thread::spawn(move || drop(other)).join().unwrap();
        assert!(oldest_living() > second, "none of them lives");
    }
}
