// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When something happens. Every part is told the time and none reads a
//! clock, so a test says when things happen.

use std::time::Duration;

/// A moment, on both of the clocks that count here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// The clock that never goes back, which also counts while the machine
    /// sleeps: waits, pauses and the pace go by it.
    pub tick: Duration,
    /// The wall's clock, in seconds since 1970: what the store keeps goes
    /// by it.
    pub wall: u64,
}

impl Now {
    /// This moment and `later`.
    #[must_use]
    pub fn after(self, later: Duration) -> Now {
        Now { tick: self.tick + later, wall: self.wall + later.as_secs() }
    }
}
