// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `button(..).hold(..)`: a command that runs only once its button has been
//! held for a while (section 12).
//!
//! The pointer, or Enter or Space, starts a [`Holding`], which the button's
//! clock fills. Letting go, moving off, Escape and losing the focus end it
//! with nothing sent. A full one sends the command once, and the press that
//! filled it sends nothing more. The screen reader and switch access cannot
//! hold, so their press asks the question a `confirm` command asks instead.
//! Between holds the clock is asked for nothing.
//!
//! A program that was busy may not have heard yet that the button was let
//! go, so a tick that comes late ends no hold: the one after it does, once
//! what waited has been heard ([`LATE`]).
//!
//! When a hold never ends, compare `due` with the window's clock.

use std::time::Duration;

use dukui_platform::Named;

/// How often the fill is drawn while the button is held.
const FRAME: Duration = Duration::from_millis(16);

/// How many steps the fill takes for a person who reduces motion.
const STEPS: u32 = 10;

/// How late a tick may be and still end a hold. Behind one that is later the
/// release of the button may wait, as the program heard nothing meanwhile.
const LATE: Duration = Duration::from_millis(100);

/// What holds the button down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Held {
    Pointer,
    Key(Named),
}

/// A press that has not yet lasted long enough.
#[derive(Clone, Copy, Debug)]
pub(super) struct Holding {
    pub(super) by: Held,
    started: Duration,
    length: Duration,
    reduce_motion: bool,
    /// How much of the length is done, as the fill shows it.
    pub(super) filled: f64,
    /// When the fill is next drawn, or the press is long enough.
    pub(super) due: Duration,
}

impl Holding {
    pub(super) fn new(by: Held, now: Duration, length: Duration, reduce_motion: bool) -> Holding {
        let mut holding =
            Holding { by, started: now, length, reduce_motion, filled: 0.0, due: now };
        holding.due = holding.next(now);
        holding
    }

    /// When after `now` the button next changes: a frame on, or the next
    /// tenth of the length, and never past its end.
    fn next(&self, now: Duration) -> Duration {
        let end = self.started.saturating_add(self.length);
        let next = if self.reduce_motion {
            let step = self.length / STEPS;
            let done = now.saturating_sub(self.started);
            let steps = done.as_nanos() / step.as_nanos().max(1) + 1;
            let steps = u32::try_from(steps).unwrap_or(STEPS).min(STEPS);
            self.started.saturating_add(step * steps)
        } else {
            now.saturating_add(FRAME)
        };
        next.min(end)
    }

    /// Fills to `now`. Returns whether the press lasted long enough.
    pub(super) fn tick(&mut self, now: Duration) -> bool {
        let done = now.saturating_sub(self.started);
        if done >= self.length {
            let is_late = now.saturating_sub(self.due) > LATE;
            (self.filled, self.due) = (1.0, now);
            return !is_late;
        }
        self.filled = done.as_secs_f64() / self.length.as_secs_f64();
        if self.reduce_motion {
            self.filled = (self.filled * f64::from(STEPS)).floor() / f64::from(STEPS);
        }
        self.due = self.next(now);
        false
    }
}
