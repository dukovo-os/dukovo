// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking the app whether to give up: a check runs on its own thread, and a
//! key that comes makes its answer worthless.

use std::cell::Cell;

/// The most bytes a reader goes through between two questions.
const STEP: usize = 32 * 1024;

/// The app's `stop`, asked as a reader goes through the text.
pub(crate) struct Stop<'a> {
    ask: &'a dyn Fn() -> bool,
    next: Cell<usize>,
    stopped: Cell<bool>,
}

impl<'a> Stop<'a> {
    pub(crate) fn new(ask: &'a dyn Fn() -> bool) -> Stop<'a> {
        Stop { ask, next: Cell::new(0), stopped: Cell::new(false) }
    }

    /// Whether to give up, asked when the reader at byte `at` has gone far
    /// enough since the last question.
    pub(crate) fn at(&self, at: usize) -> bool {
        if at >= self.next.get() {
            self.next.set(at.saturating_add(STEP));
            return self.now();
        }
        self.stopped.get()
    }

    /// Whether to give up, asked at once.
    pub(crate) fn now(&self) -> bool {
        if !self.stopped.get() {
            self.stopped.set((self.ask)());
        }
        self.stopped.get()
    }

    /// A further reader starts again at the front of the text.
    pub(crate) fn rewind(&self) {
        self.next.set(0);
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.get()
    }
}
