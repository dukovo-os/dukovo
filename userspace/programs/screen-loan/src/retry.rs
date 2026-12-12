// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a service that went away is asked again (ADR 0849).
//!
//! The desktop goes on without consoled and without inputd. While one
//! is away it is asked again: a second after it went, and after each
//! try that fails, twice as long after as the time before, up to a
//! minute. A still desktop is woken for nothing else, so the tries thin
//! out for a service that stays away.

/// How long after a service went it is first asked again, in
/// nanoseconds.
const FIRST_NS: u64 = 1_000_000_000;

/// The longest between two tries.
const MOST_NS: u64 = 60_000_000_000;

/// When a service is next asked again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retry {
    /// When, on the monotonic clock, if a try is to be made.
    at: Option<u64>,
    /// How long after a try that fails the next one is.
    wait_ns: u64,
}

impl Retry {
    /// No try is to be made: the service is there, or will not have
    /// the desktop.
    pub const fn none() -> Retry {
        Retry { at: None, wait_ns: FIRST_NS }
    }

    /// The service went away at `now_ns`: it is asked again a second
    /// later.
    pub const fn away(now_ns: u64) -> Retry {
        Retry { at: Some(now_ns + FIRST_NS), wait_ns: 2 * FIRST_NS }
    }

    /// When the next try is, if one is to be made.
    pub const fn due(self) -> Option<u64> {
        self.at
    }

    /// Whether a try is to be made at `now_ns`.
    pub fn is_due(self, now_ns: u64) -> bool {
        self.at.is_some_and(|at| at <= now_ns)
    }

    /// A try is under way: no other is made until it has failed.
    pub const fn tried(&mut self) {
        self.at = None;
    }

    /// The try failed at `now_ns`: the next is twice as long after it
    /// as this one was after the one before, a minute at the most.
    pub fn failed(&mut self, now_ns: u64) {
        self.at = Some(now_ns + self.wait_ns);
        self.wait_ns = (self.wait_ns * 2).min(MOST_NS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;

    #[test]
    fn a_service_that_stays_away_is_asked_ever_more_slowly_up_to_a_minute() {
        assert_eq!(Retry::none().due(), None);
        let mut retry = Retry::away(100);
        assert!(!retry.is_due(100 + SECOND - 1) && retry.is_due(100 + SECOND));
        let mut now = 100 + SECOND;
        for after in [2, 4, 8, 16, 32, 60, 60] {
            // No other try while one is under way.
            retry.tried();
            assert_eq!(retry.due(), None);
            retry.failed(now);
            assert_eq!(retry.due(), Some(now + after * SECOND));
            now += after * SECOND;
        }
        // Gone again after it was back: from a second, as at first.
        assert_eq!(Retry::away(now).due(), Some(now + SECOND));
    }
}
