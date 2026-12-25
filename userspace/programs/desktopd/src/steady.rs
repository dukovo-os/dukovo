// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clock that spans of time are measured on. The wall clock is set, by
//! timed(8) or by the person, and a span measured on it then stands still or
//! runs out at once; this one only goes on.

use std::time::{Duration, Instant};

/// The monotonic clock, as [`Instant`]s. A test hands it the clock of its
/// app, which the test moves on.
#[derive(Clone, Copy, Debug)]
pub struct Steady {
    read: fn() -> u64,
    /// The instant at which the clock reads zero.
    zero: Instant,
}

impl Steady {
    /// The clock that `read` tells, in nanoseconds.
    #[must_use]
    pub fn by(read: fn() -> u64) -> Steady {
        Steady { read, zero: Instant::now() }
    }

    /// The instant it is.
    #[must_use]
    pub fn now(self) -> Instant {
        self.zero + Duration::from_nanos((self.read)())
    }

    /// The instant at which the clock read zero, where a test's app starts.
    #[cfg(test)]
    pub(crate) fn zero(self) -> Instant {
        self.zero
    }
}

impl Default for Steady {
    fn default() -> Steady {
        Steady::by(sysapi::time::monotonic_ns)
    }
}
