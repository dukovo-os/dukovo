// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long to wait before trying again what failed (section 18.8 of the
//! design).

use std::time::Duration;

/// The shortest first wait: a shorter one would try without a rest.
const SHORTEST: Duration = Duration::from_millis(1);

/// The waits between tries of something that fails, such as a connection
/// or a send: the first wait, then twice as long each time up to the
/// longest, each changed by up to a fifth at random, so that a thousand
/// clients of a server that comes back do not all call at once.
///
/// `.reconnect(..)` of a subscription's stream takes one. A model that
/// tries again by itself keeps one and steps it:
///
/// ```ignore
/// OutboxCommand::Failed(_) => {
///     self.retry_at = Some(cx.now() + self.backoff.next(cx.random()));
/// }
/// OutboxCommand::Sent(_) => self.backoff.reset(),
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backoff {
    first: Duration,
    longest: Duration,
    /// The next wait, before its random part.
    wait: Duration,
}

impl Backoff {
    /// Waits of a second at first and a minute at most, for a server.
    #[must_use]
    pub fn standard() -> Backoff {
        Backoff::new(Duration::from_secs(1), Duration::from_secs(60))
    }

    /// Waits of `first` at first and `longest` at most, before the random
    /// part. A `first` under a millisecond is taken as one, and a
    /// `longest` under `first` as `first`.
    #[must_use]
    pub fn new(first: Duration, longest: Duration) -> Backoff {
        let first = first.max(SHORTEST);
        Backoff { first, longest: longest.max(first), wait: first }
    }

    /// The next wait, with its random part from `random`, such as
    /// `cx.random()`. The one after it is twice as long.
    #[must_use = "the wait is what this gives"]
    pub fn next(&mut self, random: u64) -> Duration {
        let wait = self.wait;
        self.wait = wait.saturating_mul(2).min(self.longest);
        // From four fifths of the wait to six, by where `random` is in its
        // range.
        let fifth = wait / 5;
        let most = u64::try_from(fifth.as_nanos()).unwrap_or(u64::MAX).saturating_mul(2);
        let part = (u128::from(most) * u128::from(random)) >> 64;
        let part = Duration::from_nanos(u64::try_from(part).unwrap_or(most));
        (wait - fifth).saturating_add(part)
    }

    /// Starts again from the first wait, after a success.
    pub fn reset(&mut self) {
        self.wait = self.first;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the middle of its range, `random` changes a wait by nothing.
    const MIDDLE: u64 = 1 << 63;

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn waits_double_up_to_the_longest_and_start_again() {
        let mut backoff = Backoff::standard();
        let waits: Vec<Duration> = (0..8).map(|_| backoff.next(MIDDLE)).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60].map(seconds));
        backoff.reset();
        assert_eq!(backoff.next(MIDDLE), seconds(1));
    }

    #[test]
    fn the_random_part_is_a_fifth_at_most() {
        for (random, wait) in [(0, 8), (u64::MAX, 11)] {
            let mut backoff = Backoff::new(seconds(10), seconds(10));
            assert_eq!(backoff.next(random).as_secs(), wait, "{random}");
        }
    }

    #[test]
    fn bounds_that_make_no_sense_are_mended() {
        let mut backoff = Backoff::new(Duration::ZERO, Duration::ZERO);
        assert_eq!(backoff.next(MIDDLE), SHORTEST);
        assert_eq!(backoff.next(MIDDLE), SHORTEST);
        let mut backoff = Backoff::new(Duration::MAX, Duration::MAX);
        assert!(backoff.next(u64::MAX) > seconds(1));
        assert!(backoff.next(u64::MAX) > seconds(1));
    }
}
