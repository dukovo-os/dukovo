// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Something that several threads use in turns, in the order they came.
//!
//! A copy asks a phone for one part after the other with hardly a pause. A
//! mutex would let it have the phone again and again while somebody who
//! wants to look into a folder waits.

use std::ops::{Deref, DerefMut};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// A `T` that is used in turns.
#[derive(Debug, Default)]
pub struct Turns<T> {
    line: Mutex<Line>,
    moved: Condvar,
    used: Mutex<T>,
}

/// The numbers of the next who comes and of who is in turn.
#[derive(Debug, Default)]
struct Line {
    next: u64,
    now: u64,
}

/// The turn of one thread, until it is dropped.
#[derive(Debug)]
pub struct Turn<'a, T> {
    /// None only while it is dropped.
    used: Option<MutexGuard<'a, T>>,
    turns: &'a Turns<T>,
}

impl<T> Turns<T> {
    /// `used`, in turns.
    pub fn new(used: T) -> Turns<T> {
        Turns { line: Mutex::default(), moved: Condvar::new(), used: Mutex::new(used) }
    }

    /// Waits until all who came before are done.
    pub fn take(&self) -> Turn<'_, T> {
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        let number = line.next;
        line.next += 1;
        while line.now != number {
            line = self.moved.wait(line).unwrap_or_else(PoisonError::into_inner);
        }
        drop(line);
        let used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        Turn { used: Some(used), turns: self }
    }
}

impl<T> Drop for Turn<'_, T> {
    fn drop(&mut self) {
        self.used = None;
        self.turns.line.lock().unwrap_or_else(PoisonError::into_inner).now += 1;
        self.turns.moved.notify_all();
    }
}

impl<T> Deref for Turn<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.used.as_deref().expect("it is there until the turn is over")
    }
}

impl<T> DerefMut for Turn<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.used.as_deref_mut().expect("it is there until the turn is over")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    use super::Turns;

    #[test]
    fn whoever_waits_comes_before_who_was_just_there() {
        let order = Arc::new(Turns::new(Vec::new()));
        let mut first = order.take();
        let other = thread::spawn({
            let order = order.clone();
            move || order.take().push("other")
        });
        while order.line.lock().unwrap().next < 2 {
            thread::sleep(Duration::from_millis(1));
        }
        first.push("first");
        drop(first);
        order.take().push("first again");
        other.join().unwrap();
        assert_eq!(*order.take(), ["first", "other", "first again"]);
    }
}
