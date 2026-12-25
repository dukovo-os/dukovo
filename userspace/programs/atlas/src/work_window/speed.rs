// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How fast a job writes, from what it has written at one second and the
//! next. docd gives no speed: the window measures while it is open.

use std::collections::VecDeque;

use dukui::DateTime;

/// How many measures are kept, for the line over time.
const KEPT: usize = 60;
/// Over how many of the last ones "now" is: one alone jumps about.
const NOW: usize = 3;

/// The speed of one job over time.
#[derive(Clone, Debug, Default)]
pub(super) struct Speed {
    /// When it was measured last, and how many bytes were done then.
    last: Option<(DateTime, u64)>,
    /// Bytes a second, the oldest first.
    all: VecDeque<u64>,
}

impl Speed {
    /// The job had done `bytes` at `now`.
    pub(super) fn sample(&mut self, now: DateTime, bytes: u64) {
        if let Some((then, before)) = self.last {
            let seconds = now.since(then).as_secs_f64();
            if seconds <= 0.0 {
                return;
            }
            let a_second = bytes.saturating_sub(before) as f64 / seconds;
            self.all.push_back(a_second.round() as u64);
            if self.all.len() > KEPT {
                self.all.pop_front();
            }
        }
        self.last = Some((now, bytes));
    }

    /// The job rests: the time until it goes on again is none of its speed.
    pub(super) fn rest(&mut self) {
        self.last = None;
    }

    /// Bytes a second just now, once that can be told.
    pub(super) fn now(&self) -> Option<u64> {
        let count = self.all.len().min(NOW);
        let sum: u64 = self.all.iter().rev().take(count).sum();
        (count > 0).then(|| sum / count as u64)
    }

    /// Each measure as a share of the fastest one, the oldest first.
    pub(super) fn shares(&self) -> Vec<f64> {
        let most = self.all.iter().copied().max().unwrap_or(0).max(1);
        self.all.iter().map(|&one| one as f64 / most as f64).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui::DateTime;

    use super::{KEPT, Speed};

    #[test]
    fn the_speed_is_the_bytes_between_two_measures_over_the_time_between_them() {
        let start = DateTime::from(std::time::SystemTime::UNIX_EPOCH);
        let at = |seconds| start.plus(Duration::from_secs(seconds));
        let mut speed = Speed::default();
        speed.sample(at(0), 0);
        assert_eq!(speed.now(), None, "one measure tells no speed");
        speed.sample(at(2), 200);
        assert_eq!(speed.now(), Some(100));
        speed.sample(at(2), 900);
        assert_eq!(speed.now(), Some(100), "no time went by");
        speed.sample(at(3), 500);
        assert_eq!(speed.now(), Some(200));
        assert_eq!(speed.shares(), [1.0 / 3.0, 1.0]);
        for second in 4..200 {
            speed.sample(at(second), 500);
        }
        assert_eq!(speed.shares().len(), KEPT);
        assert_eq!(speed.now(), Some(0));
    }

    #[test]
    fn a_rest_does_not_slow_it_down() {
        let start = DateTime::from(std::time::SystemTime::UNIX_EPOCH);
        let at = |seconds| start.plus(Duration::from_secs(seconds));
        let mut speed = Speed::default();
        speed.sample(at(0), 0);
        speed.sample(at(1), 100);
        speed.rest();
        speed.sample(at(1000), 150);
        assert_eq!(speed.now(), Some(100), "from now on it is measured again");
        speed.sample(at(1001), 250);
        assert_eq!(speed.shares(), [1.0, 1.0]);
    }
}
