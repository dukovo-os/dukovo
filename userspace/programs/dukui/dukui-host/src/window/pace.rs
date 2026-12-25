// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the window is painted: at most once for each time its screen
//! shows, and not at all while nothing is new.
//!
//! Wayland says when a window that asked is to be painted, and never does
//! for one that nobody sees. Windows does once it has nothing else to tell
//! the window, also while the person drags its edge, when nobody here gets a
//! turn to look at the time. X11 and macOS paint whenever they are told to,
//! so the time is kept here for them.

use std::time::{Duration, Instant};

/// How long a screen shows a picture unless it says otherwise.
const REFRESH: Duration = Duration::from_nanos(16_666_667);

/// The longest a screen is believed to show a picture. A rate below one a
/// second is no screen's, and would leave the window standing still.
const SLOWEST: Duration = Duration::from_secs(1);

/// The window's pace.
#[derive(Debug)]
pub(super) struct Pace {
    /// How long the screen shows a picture.
    pub refresh: Duration,
    last: Option<Instant>,
    due: bool,
}

impl Pace {
    pub fn new() -> Pace {
        Pace { refresh: REFRESH, last: None, due: false }
    }

    /// Something is to be painted.
    pub fn ask(&mut self) {
        self.due = true;
    }

    /// When it is, if anything: a time that has passed is now.
    pub fn next(&self) -> Option<Option<Instant>> {
        self.due.then(|| self.last.and_then(|last| last.checked_add(self.refresh)))
    }

    /// It was painted, at `now`.
    pub fn painted(&mut self, now: Instant) {
        (self.last, self.due) = (Some(now), false);
    }
}

/// How long a screen that shows `rate` thousandths of a picture a second
/// shows each: none for a screen that says nothing.
pub(super) fn refresh_of(rate: Option<u32>) -> Option<Duration> {
    let rate = rate.filter(|rate| *rate > 0)?;
    Some(Duration::from_nanos(1_000_000_000_000 / u64::from(rate)).min(SLOWEST))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_painted_once_a_refresh_and_waits_for_nothing_when_nothing_is_new() {
        let mut pace = Pace::new();
        assert_eq!(pace.next(), None);
        pace.ask();
        assert_eq!(pace.next(), Some(None), "the first at once");
        let now = Instant::now();
        pace.painted(now);
        assert_eq!(pace.next(), None);
        pace.ask();
        assert_eq!(pace.next(), Some(Some(now + REFRESH)));
    }

    #[test]
    fn a_screen_s_rate_is_the_time_between_its_pictures() {
        assert_eq!(refresh_of(Some(50_000)), Some(Duration::from_millis(20)));
        assert_eq!(refresh_of(Some(1)), Some(SLOWEST));
        assert_eq!(refresh_of(Some(0)), None);
        assert_eq!(refresh_of(None), None);
    }
}
