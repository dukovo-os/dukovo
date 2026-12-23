// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers by which the app and actionsd(8) name a mark (ADR 1045):
//! drawn at random and kept in files with the marks, so that no two of an
//! app's are ever alike, also after it starts again.
//!
//! A chain keeps copies of the marks it met, on any thread. The copies of
//! one mark share its number, and through it each learns that the mark
//! ended when the person took the app back from the client that left it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use crate::rng::Rng;

/// The highest number: 63 bits, all that an integer of a TOML file holds.
const HIGHEST: u64 = i64::MAX as u64;

/// How many numbers are known before those of marks that are gone are let
/// go of for the first time.
const FEW: usize = 1024;

/// The number of a mark, which every copy of the mark shares.
#[derive(Clone, Debug)]
pub(super) struct Number(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    number: u64,
    /// The person ended the mark.
    ended: AtomicBool,
    /// The person was asked about the mark.
    asked: AtomicBool,
}

impl PartialEq for Number {
    fn eq(&self, other: &Number) -> bool {
        self.0.number == other.0.number
    }
}

/// The numbers of an app's marks.
#[derive(Default)]
struct Numbers {
    /// A generator of their own, so that a mark never moves what
    /// `cx.random` draws.
    rng: Option<Rng>,
    /// Those of the marks that something holds still.
    held: HashMap<u64, Weak<Shared>>,
    /// How many `held` may be before those of no mark are let go of: twice
    /// as many as were left the last time, so that each costs little.
    most: usize,
}

thread_local! {
    /// The numbers of the app that runs on this thread.
    static NUMBERS: RefCell<Numbers> = RefCell::default();
}

/// Forgets the numbers of the app that ran on this thread before.
pub(super) fn forget() {
    NUMBERS.take();
}

/// The marks of these `numbers` end, with every copy of them.
pub(crate) fn end_numbers(numbers: &[u64]) {
    NUMBERS.with_borrow(|known| {
        for held in numbers.iter().filter_map(|number| known.held.get(number)?.upgrade()) {
            held.ended.store(true, Ordering::Relaxed);
        }
    });
}

impl Number {
    /// A number that no mark of the app's has.
    pub(super) fn draw() -> Number {
        NUMBERS.with_borrow_mut(|known| {
            loop {
                let number = known.rng.get_or_insert_with(Rng::from_system).next_u64() & HIGHEST;
                if let Some(drawn) = known.take(number) {
                    return drawn;
                }
            }
        })
    }

    /// The number a file has for a mark, or another when no mark may have
    /// that one or one that lives has it, as after a file was copied.
    pub(super) fn kept(number: u64) -> Number {
        NUMBERS.with_borrow_mut(|known| known.take(number)).unwrap_or_else(Number::draw)
    }

    pub(super) fn get(&self) -> u64 {
        self.0.number
    }

    pub(super) fn has_ended(&self) -> bool {
        self.0.ended.load(Ordering::Relaxed)
    }

    /// The person is asked about the mark, and every copy of it.
    pub(super) fn ask(&self) {
        self.0.asked.store(true, Ordering::Relaxed);
    }

    pub(super) fn was_asked(&self) -> bool {
        self.0.asked.load(Ordering::Relaxed)
    }
}

impl Numbers {
    /// Gives `number` out, unless it is one no mark may have or a mark that
    /// something holds has it.
    fn take(&mut self, number: u64) -> Option<Number> {
        let held = self.held.get(&number).is_some_and(|held| held.strong_count() > 0);
        if held || !(1..=HIGHEST).contains(&number) {
            return None;
        }
        if self.held.len() >= self.most.max(FEW) {
            self.held.retain(|_, held| held.strong_count() > 0);
            self.most = 2 * self.held.len();
        }
        let (ended, asked) = (AtomicBool::new(false), AtomicBool::new(false));
        let shared = Arc::new(Shared { number, ended, asked });
        self.held.insert(number, Arc::downgrade(&shared));
        Some(Number(shared))
    }
}

#[cfg(test)]
mod tests {
    use super::{FEW, HIGHEST, NUMBERS, Number, end_numbers, forget};

    #[test]
    fn a_number_from_a_file_is_kept_while_no_mark_has_it() {
        let kept = Number::kept(7);
        assert_eq!(kept.get(), 7);
        assert_ne!(Number::kept(7).get(), 7, "a mark that lives has it");
        drop(kept);
        assert_eq!(Number::kept(7).get(), 7);
        for bad in [0, HIGHEST + 1, u64::MAX] {
            assert!((1..=HIGHEST).contains(&Number::kept(bad).get()), "{bad}");
        }
    }

    #[test]
    fn an_end_reaches_every_copy_of_its_number_alone() {
        let (ends, stays) = (Number::draw(), Number::draw());
        let copy = std::thread::scope(|scope| {
            let copy = ends.clone();
            end_numbers(&[ends.get(), 3]);
            scope.spawn(move || copy.has_ended()).join().unwrap()
        });
        assert!(copy && ends.has_ended() && !stays.has_ended());
    }

    #[test]
    fn the_numbers_of_marks_that_are_gone_are_let_go_of() {
        forget();
        let kept = Number::draw();
        for _ in 0..10 * FEW {
            Number::draw();
        }
        assert!(NUMBERS.with_borrow(|known| known.held.len()) <= FEW + 1);
        assert_ne!(Number::kept(kept.get()), kept);
    }
}
