// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a task at `Priority::Background` may start while the machine is
//! to use little power (section 18.6 of the design).
//!
//! On battery they run one at a time. While the machine saves power, runs
//! hot or has little charge, those not started wait here, each for 15
//! minutes at most; then it runs anyway, one at a time, so that a backlog
//! ends. A `.latest` write and a stream never wait: the person's work is
//! to be saved, and a stream waits by itself. Everything here is on the UI
//! thread, and a task that waits has not begun: its work is still with its
//! record in [`Tasks`](super::tasks::Tasks). A background task that does
//! not run: [`Held::next`] says why.

use std::collections::VecDeque;
use std::time::Duration;

use super::shared::TaskId;
use crate::DateTime;
use crate::power::Background;

/// The longest a task is held.
const HELD_MOST: Duration = Duration::from_mins(15);

/// The background tasks that wait to start, in the order they came.
#[derive(Debug, Default)]
pub(super) struct Held {
    pace: Background,
    waiting: VecDeque<(TaskId, DateTime)>,
}

impl Held {
    /// Has them run at `pace` from now on.
    pub(super) fn set_pace(&mut self, pace: Background) {
        self.pace = pace;
    }

    /// Whether each task starts as it comes.
    pub(super) fn is_free(&self) -> bool {
        self.pace == Background::Freely
    }

    /// Has the task `id` wait, from `now`.
    pub(super) fn push(&mut self, id: TaskId, now: DateTime) {
        self.waiting.push_back((id, now));
    }

    /// The task `id` ended before it began.
    pub(super) fn forget(&mut self, id: TaskId) {
        self.waiting.retain(|(waiting, _)| *waiting != id);
    }

    pub(super) fn len(&self) -> usize {
        self.waiting.len()
    }

    /// The task to start at `now`, if one may, while one runs or not.
    pub(super) fn next(&mut self, now: DateTime, one_runs: bool) -> Option<TaskId> {
        let (_, since) = self.waiting.front_mut()?;
        // The clock was set back: the wait counts from the new time.
        *since = (*since).min(now);
        let may = match self.pace {
            Background::Freely => true,
            Background::OneByOne => !one_runs,
            Background::Held => !one_runs && now.since(*since) >= HELD_MOST,
        };
        if may { self.waiting.pop_front().map(|(id, _)| id) } else { None }
    }

    /// When the first of them has been held for long enough, if one is
    /// held. None while `one_runs`, whose end brings the next.
    pub(super) fn until(&self, one_runs: bool) -> Option<DateTime> {
        let held = self.pace == Background::Held && !one_runs;
        let (_, since) = self.waiting.front().filter(|_| held)?;
        since.checked_add(HELD_MOST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: u64) -> DateTime {
        let start: DateTime = "2026-12-22T08:00:00Z".parse().unwrap();
        start.checked_add(Duration::from_mins(minutes)).unwrap()
    }

    fn two_held_at(pace: Background) -> (Held, TaskId, TaskId) {
        let (one, other) = (TaskId::new(), TaskId::new());
        let mut held = Held::default();
        held.set_pace(pace);
        held.push(one, at(0));
        held.push(other, at(5));
        (held, one, other)
    }

    #[test]
    fn on_battery_the_next_starts_once_none_runs() {
        let (mut held, one, other) = two_held_at(Background::OneByOne);
        assert_eq!(held.until(false), None, "the end of the one that runs brings the next");
        assert_eq!(held.next(at(5), true), None);
        assert_eq!(held.next(at(5), false), Some(one));
        assert_eq!(held.next(at(5), false), Some(other));
        assert_eq!(held.next(at(5), false), None);
    }

    #[test]
    fn a_task_is_held_for_a_quarter_of_an_hour_at_most() {
        let (mut held, one, other) = two_held_at(Background::Held);
        assert_eq!(held.until(false), Some(at(15)));
        assert_eq!(held.next(at(14), false), None);
        assert_eq!(held.next(at(15), true), None, "one at a time");
        assert_eq!(held.until(true), None, "a moment that passed would never let the loop rest");
        assert_eq!(held.next(at(15), false), Some(one));
        assert_eq!(held.until(false), Some(at(20)));
        assert_eq!(held.next(at(20), false), Some(other));
    }

    #[test]
    fn power_that_comes_back_starts_them_all() {
        let (mut held, one, other) = two_held_at(Background::Held);
        held.set_pace(Background::Freely);
        assert_eq!(held.until(false), None);
        assert_eq!([held.next(at(6), true), held.next(at(6), true)], [Some(one), Some(other)]);
    }

    #[test]
    fn a_clock_set_back_holds_no_task_for_longer() {
        let (mut held, one, _) = two_held_at(Background::Held);
        held.waiting[0].1 = at(600);
        assert_eq!(held.next(at(1), false), None);
        assert_eq!(held.next(at(16), false), Some(one));
    }
}
