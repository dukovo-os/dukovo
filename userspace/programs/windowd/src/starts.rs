// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often a program of the desktop's own is started: one that fell over
//! once is back at once, and one that cannot run is not started over and
//! over.

use std::collections::VecDeque;

/// How many times within [`MINUTE_NS`] a program is started.
const STARTS_MOST: usize = 3;

/// A minute, on the monotonic clock.
pub const MINUTE_NS: u64 = 60_000_000_000;

/// When a program was started, within the last minute.
#[derive(Debug, Default)]
pub struct Starts(VecDeque<u64>);

impl Starts {
    /// Whether it may be started at `now_ns`.
    pub fn may(&self, now_ns: u64) -> bool {
        self.due().is_none_or(|due| due <= now_ns)
    }

    /// It is started at `now_ns`.
    pub fn started(&mut self, now_ns: u64) {
        while self.0.front().is_some_and(|first| now_ns.saturating_sub(*first) >= MINUTE_NS) {
            self.0.pop_front();
        }
        self.0.push_back(now_ns);
    }

    /// Whether it was started once within the last minute: what kept it
    /// from running is said for the first start alone.
    pub fn is_first(&self) -> bool {
        self.0.len() == 1
    }

    /// From when it may be started again, once it was started as often as
    /// a minute lets: when the first of those starts is a minute past.
    pub fn due(&self) -> Option<u64> {
        let first = self.0.front().filter(|_| self.0.len() >= STARTS_MOST);
        first.map(|first| first.saturating_add(MINUTE_NS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_started_three_times_in_a_minute_and_then_as_each_start_ages() {
        let mut starts = Starts::default();
        for now in [5, 10, 20] {
            assert!(starts.may(now));
            starts.started(now);
            assert_eq!(starts.is_first(), now == 5);
        }
        assert_eq!(starts.due(), Some(5 + MINUTE_NS));
        assert!(!starts.may(4 + MINUTE_NS) && starts.may(5 + MINUTE_NS));
        starts.started(5 + MINUTE_NS);
        assert_eq!(starts.due(), Some(10 + MINUTE_NS));
        // Long after, it starts afresh.
        assert!(starts.may(9 * MINUTE_NS));
        starts.started(9 * MINUTE_NS);
        assert!(starts.is_first() && starts.due().is_none());
    }
}
