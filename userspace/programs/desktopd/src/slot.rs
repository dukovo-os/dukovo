// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where an answer is put that comes later, from the window server or from
//! notifyd, and what waits for it there ([`Slot::filled`]). Whoever takes a
//! [`Slot`] fills it once, also when no answer can come any more: a command
//! that waits at one that nobody fills ends only as its call does.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

/// Where one answer is put.
pub struct Slot<T>(Arc<Mutex<Heard<T>>>);

struct Heard<T> {
    answer: Option<T>,
    waker: Option<Waker>,
}

impl<T> Default for Slot<T> {
    fn default() -> Slot<T> {
        Slot(Arc::new(Mutex::new(Heard { answer: None, waker: None })))
    }
}

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Slot<T> {
        Slot(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Slot<T> {
    /// Whether the two are one place.
    fn eq(&self, other: &Slot<T>) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> fmt::Debug for Slot<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Slot")
    }
}

impl<T> Slot<T> {
    fn locked(&self) -> MutexGuard<'_, Heard<T>> {
        // Every change under the lock leaves it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer is `answer`.
    pub fn fill(&self, answer: T) {
        let mut heard = self.locked();
        heard.answer = Some(answer);
        if let Some(waker) = heard.waker.take() {
            waker.wake();
        }
    }

    /// The answer, for a command to wait for.
    #[must_use]
    pub fn filled(self) -> Filled<T> {
        Filled(self)
    }
}

/// The answer that a [`Slot`] gets.
#[derive(Debug)]
pub struct Filled<T>(Slot<T>);

impl<T> Future for Filled<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut heard = self.0.locked();
        if let Some(answer) = heard.answer.take() {
            return Poll::Ready(answer);
        }
        heard.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
