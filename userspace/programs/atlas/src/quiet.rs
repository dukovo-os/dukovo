// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is mostly quick, and shows nothing until it takes a while: a sheet
//! that comes and goes at once is only a flash to the person.

use std::time::Duration;

use dukui::Subscription;
use dukui::prelude::*;

use crate::commands::AtlasCommand;

/// How long nothing shows.
pub const QUIET: Duration = Duration::from_millis(400);

/// Something that began at this moment, and that nothing shows of yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quiet(DateTime);

impl Quiet {
    /// Of what begins at `now`.
    #[must_use]
    pub fn from(now: DateTime) -> Quiet {
        Quiet(now)
    }

    /// Whether it is to show at `now`. A clock that was set back does not
    /// tell how long it took, and it shows.
    #[must_use]
    pub fn is_over(self, now: DateTime) -> bool {
        now < self.0 || now.since(self.0) >= QUIET
    }

    /// Sends the time through `make`, often enough to see that it is over.
    pub fn looks(make: fn(DateTime) -> AtlasCommand) -> Subscription<AtlasCommand> {
        every(QUIET / 4, make)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_over_after_a_while_and_when_the_clock_goes_back() {
        let begun = DateTime::from(std::time::SystemTime::UNIX_EPOCH);
        let quiet = Quiet::from(begun);
        assert!(!quiet.is_over(begun));
        assert!(!quiet.is_over(begun.plus(QUIET / 2)));
        assert!(quiet.is_over(begun.plus(QUIET)));
        assert!(quiet.is_over(begun.minus(QUIET / 2)));
    }
}
