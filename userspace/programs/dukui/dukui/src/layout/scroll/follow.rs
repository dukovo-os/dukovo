// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scroll across that follows what its content lays side by side, as
//! the column browser's columns (`collection::browser`): the content is
//! at least as wide as the view, the scroll brings into sight the span the
//! content asks for and the whole of the span a focused widget is in, and
//! it glides there. Spans are in logical pixels from the content's start,
//! so they hold in a right-to-left region too. When the scroll goes to the
//! wrong place, compare the span asked for with the content's widths.

use std::cell::RefCell;
use std::mem;
use std::time::Duration;

/// How long a glide takes.
const GLIDE: Duration = Duration::from_millis(200);

/// How long a glide waits between two steps: a refresh at 60 Hz.
const STEP: Duration = Duration::from_millis(16);

/// What the content of a following scroll tells it.
#[derive(Default)]
pub(crate) struct Follow {
    aim: RefCell<Aim>,
}

#[derive(Default)]
struct Aim {
    /// The parts of the content that are shown whole when a widget in them
    /// is brought into sight, each from where to where.
    spans: Vec<(f64, f64)>,
    /// The span the next layout brings into sight.
    wanted: Option<(f64, f64)>,
}

impl Follow {
    /// Takes the spans of the content's last layout.
    pub(crate) fn set_spans(&self, spans: Vec<(f64, f64)>) {
        self.aim.borrow_mut().spans = spans;
    }

    /// Has the scroll bring the span from `start` to `end` into sight as it
    /// is laid out.
    pub(crate) fn want(&self, start: f64, end: f64) {
        self.aim.borrow_mut().wanted = Some((start, end));
    }

    /// Takes over what `old` holds, as a later view's content does.
    pub(crate) fn take_from(&self, old: &Follow) {
        *self.aim.borrow_mut() = mem::take(&mut *old.aim.borrow_mut());
    }

    pub(super) fn take_wanted(&self) -> Option<(f64, f64)> {
        self.aim.borrow_mut().wanted.take()
    }

    /// The span from `start` to `end`, widened to the whole of the span
    /// it starts in, when that fits in a view `view` wide: a wider one
    /// would show its start and hide the widget.
    pub(super) fn whole(&self, start: f64, end: f64, view: f64) -> (f64, f64) {
        // A pixel in, as snapping may put a widget a little before its span.
        let inside = start + 1.0;
        let aim = self.aim.borrow();
        let around = aim.spans.iter().find(|(from, to)| (*from..*to).contains(&inside));
        let widened = around.map(|(from, to)| (start.min(*from), end.max(*to)));
        widened.filter(|(from, to)| to - from <= view).unwrap_or((start, end))
    }
}

/// A scroll on its way to another place across.
#[derive(Clone, Copy, Debug)]
pub(super) struct Glide {
    pub(super) from: f64,
    pub(super) to: f64,
    /// When the first step was, on the window's clock.
    began: Option<Duration>,
    /// When the next step is due.
    pub(super) due: Duration,
}

impl Glide {
    pub(super) fn new(from: f64, to: f64) -> Glide {
        Glide { from, to, began: None, due: Duration::ZERO }
    }

    /// Where the scroll is at `now`, and whether it has arrived.
    pub(super) fn step(&mut self, now: Duration) -> (f64, bool) {
        let began = *self.began.get_or_insert(now);
        let part = (now.saturating_sub(began).as_secs_f64() / GLIDE.as_secs_f64()).min(1.0);
        self.due = now + STEP;
        // It slows as it arrives.
        let eased = 1.0 - (1.0 - part).powi(3);
        (self.from + (self.to - self.from) * eased, part >= 1.0)
    }
}
