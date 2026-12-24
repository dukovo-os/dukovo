// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The theme that goes by the time of day (`look.theme` at `by-time` in
//! windowd.json(5), ADR 0871): which of the light and the dark one holds,
//! and when that is another.
//!
//! A program is told the one that holds and never `by-time`, so nothing
//! after this has a schedule of its own. The hours are kept as the screen
//! tint's are, by [`settings_file::hours`]: windowd sleeps until the next
//! time they begin or end, and asks again when the clock is set, the time
//! zone is another, or the computer woke.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, SystemTime};

use settings_file::hours::WallClock;
use sysapi::clock::{Alarm, Rang};
use window_frame::theme::Scheme;

use crate::settings::{Looks, Settings};

/// The look the settings have, with the theme that holds, and when the
/// other does.
#[derive(Debug, Default)]
pub struct ByTime {
    looks: Looks,
    clock: WallClock,
    due: Option<u64>,
}

impl ByTime {
    /// Takes the look of `settings` at `now_ns` on the monotonic clock.
    /// Returns it with the theme that holds.
    pub fn set(&mut self, settings: &Settings, now_ns: u64) -> &Looks {
        self.looks.clone_from(&settings.look);
        self.clock.clone_from(&settings.wall_clock);
        self.look_again(now_ns);
        &self.looks
    }

    /// When the other theme holds, on the monotonic clock, if the theme
    /// goes by the time.
    pub fn due(&self) -> Option<u64> {
        self.due
    }

    /// Looks at the wall clock at `now_ns`, which came to read another time
    /// than it was thought to, or the time that [`ByTime::due`] says.
    /// Returns the look if another theme holds than did.
    pub fn look_again(&mut self, now_ns: u64) -> Option<&Looks> {
        self.due = None;
        let shows = self.clock.shows(self.looks.light_hours()?, now_ns);
        self.due = shows.until_ns;
        let scheme = if shows.now { Scheme::Light } else { Scheme::Dark };
        let held = std::mem::replace(&mut self.looks.scheme, scheme);
        (held != scheme).then_some(&self.looks)
    }
}

/// How far ahead the moment is that the alarm of a [`ClockSet`] waits for,
/// which is not what it is for: ten years, so that it never wakes the
/// desktop, and few enough for every system's clock.
const AHEAD: Duration = Duration::from_hours(10 * 365 * 24);

/// What hears that the wall clock is set. The hours are waited for on the
/// monotonic clock, which goes on as it did.
#[derive(Debug)]
pub struct ClockSet {
    alarm: Alarm,
}

impl ClockSet {
    /// Hears of it from here on.
    ///
    /// # Errors
    ///
    /// When the system gives no such timer.
    pub fn new() -> io::Result<ClockSet> {
        let alarm = Alarm::new()?;
        alarm.set(SystemTime::now() + AHEAD)?;
        Ok(ClockSet { alarm })
    }

    /// The descriptor to wait on until it can be read.
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.alarm.as_fd()
    }

    /// Whether the clock was set since this was last asked.
    ///
    /// # Errors
    ///
    /// What the timer fails with, which then says nothing more.
    pub fn heard(&self) -> io::Result<bool> {
        let rang = self.alarm.heard()? != Rang::No;
        if rang {
            self.alarm.set(SystemTime::now() + AHEAD)?;
        }
        Ok(rang)
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    const DAY: u16 = 24 * 60;

    /// Settings whose theme is light from `from` minutes from now to `to`
    /// minutes from now, on a computer in UTC.
    fn light(from: u16, to: u16) -> Settings {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let minute = u16::try_from(since.as_secs() / 60 % u64::from(DAY)).unwrap();
        let mut settings = Settings::default();
        settings.look.by_time = true;
        settings.look.light_from = (minute + from) % DAY;
        settings.look.dark_from = (minute + to) % DAY;
        settings
    }

    #[test]
    fn a_theme_that_goes_by_the_time_is_the_light_one_within_its_hours_and_the_dark_one_outside() {
        let mut theme = ByTime::default();
        assert_eq!(theme.set(&light(DAY - 60, 60), 5).scheme, Scheme::Light);
        let hour = 3600 * 1_000_000_000;
        assert!(theme.due().is_some_and(|due| due > 5 && due <= 5 + hour));
        assert_eq!(theme.set(&light(60, 120), 5).scheme, Scheme::Dark);
        assert!(theme.due().is_some_and(|due| due > 5 && due <= 5 + hour));
    }

    #[test]
    fn a_theme_that_is_chosen_has_no_time_at_which_it_changes() {
        let mut theme = ByTime::default();
        theme.set(&light(60, 120), 0);
        let mut settings = light(DAY - 60, 60);
        settings.look.by_time = false;
        settings.look.scheme = Scheme::HighContrast;
        assert_eq!(theme.set(&settings, 0).scheme, Scheme::HighContrast);
        assert_eq!(theme.due(), None);
        assert_eq!(theme.look_again(0), None);
    }

    #[test]
    fn a_clock_that_nobody_sets_says_nothing() {
        let clock = ClockSet::new().unwrap();
        let mut fds = [sysapi::poll::PollFd::new(clock.waited_on(), libc::POLLIN)];
        assert_eq!(sysapi::poll::poll(&mut fds, Some(Duration::ZERO)).unwrap(), 0);
        assert!(!clock.heard().unwrap());
    }

    #[test]
    fn the_look_is_told_again_only_when_another_theme_holds() {
        let mut theme = ByTime::default();
        theme.set(&light(DAY - 60, 60), 0);
        assert_eq!(theme.look_again(1), None);
        // The clock is set two hours on, as it is for the hours when they
        // are two hours back.
        let set = light(DAY - 180, DAY - 60).look;
        (theme.looks.light_from, theme.looks.dark_from) = (set.light_from, set.dark_from);
        assert_eq!(theme.look_again(2).map(|looks| looks.scheme), Some(Scheme::Dark));
        assert!(theme.due().is_some_and(|due| due > 2));
        assert_eq!(theme.look_again(3), None);
    }
}
