// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The median, the 99th percentile and the longest of a set of times, by the
//! nearest rank, so that every number compared is read by one rule.

use std::time::Duration;

/// The spread of a time over a row's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spread {
    /// The time half the frames stayed within.
    pub median: Duration,
    /// The time 99 of 100 stayed within.
    pub p99: Duration,
    /// The longest.
    pub worst: Duration,
}

impl Spread {
    /// The spread of `times`, or none of none.
    pub fn of(mut times: Vec<Duration>) -> Option<Spread> {
        times.sort_unstable();
        let worst = *times.last()?;
        // The nearest rank: the smallest time that so many stayed within.
        let within = |percent: usize| times[(times.len() * percent).div_ceil(100).max(1) - 1];
        Some(Spread { median: within(50), p99: within(99), worst })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spread_takes_the_nearest_rank() {
        let of = |count: u64| Spread::of((1..=count).rev().map(Duration::from_millis).collect());
        let ms = Duration::from_millis;
        assert_eq!(of(0), None);
        assert_eq!(of(1), Some(Spread { median: ms(1), p99: ms(1), worst: ms(1) }));
        assert_eq!(of(100), Some(Spread { median: ms(50), p99: ms(99), worst: ms(100) }));
        assert_eq!(of(200), Some(Spread { median: ms(100), p99: ms(198), worst: ms(200) }));
    }
}
