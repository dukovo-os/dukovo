// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a running app hears that the clock was set, that the machine woke
//! past a timer's moment, and that the time zone changed (section 18.6 of
//! the design).
//!
//! The loop's own timers count from now, so they notice none of these.
//! Beside them the loop waits on an alarm of the wall clock, set to the
//! next moment something is due, which rings early when the clock is set;
//! and on the folder that holds the link to the person's zone. Neither
//! wakes an app that has nothing to do. An app that shows yesterday's
//! date: look here first.

use std::ffi::OsString;
use std::os::fd::AsFd;
use std::path::Path;
use std::time::{Duration, SystemTime};

use dukui_platform::Source;
use sysapi::clock::{Alarm, Rang};
use sysapi::watch::{Changed, Watch};

use crate::{DateTime, log};

/// The clock and the zone, watched for one app.
#[derive(Default)]
pub(super) struct ClockWatch {
    alarm: Option<Alarm>,
    /// The moment the alarm is set to, until it rings.
    set_to: Option<DateTime>,
    /// The folder of the link that names the zone, and the link's name.
    zone: Option<(Watch, OsString)>,
}

/// What a wait heard of the clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ClockHeard {
    /// The clock was set.
    pub(super) set: bool,
    /// The link that names the zone may name another.
    pub(super) zone: bool,
}

impl ClockWatch {
    /// Watches the machine's clock, and the zone that the link `zone`
    /// names. Where the system refuses either, the app goes on with what
    /// its timers notice.
    pub(super) fn new(zone: &Path) -> ClockWatch {
        // It is set at once, to a moment that says nothing, so that the
        // first wait hears of a clock set while the app starts.
        let later = SystemTime::now() + Duration::from_hours(24);
        let alarm = Alarm::new()
            .and_then(|alarm| alarm.set(later).map(|_| alarm))
            .inspect_err(|error| log::info(format_args!("no alarm of the clock: {error}")))
            .ok();
        let zone = zone.parent().zip(zone.file_name()).and_then(|(folder, name)| {
            let watch = Watch::new().and_then(|watch| watch.folder(folder).map(|_| watch));
            let watch = watch.inspect_err(|error| {
                log::info(format_args!("the time zone is not watched: {error}"));
            });
            Some((watch.ok()?, name.to_owned()))
        });
        ClockWatch { alarm, set_to: None, zone }
    }

    /// Has the alarm ring at `moment`. Returns whether the clock was set
    /// since it last was.
    pub(super) fn set_to(&mut self, moment: DateTime) -> bool {
        let Some(alarm) = &self.alarm else { return false };
        if self.set_to == Some(moment) {
            return false;
        }
        match alarm.set(moment.to_system()) {
            Ok(set) => {
                self.set_to = Some(moment);
                set
            }
            Err(error) => {
                log::info(format_args!("the alarm of the clock failed: {error}"));
                self.alarm = None;
                false
            }
        }
    }

    /// What the loop waits on for it.
    pub(super) fn sources(&self) -> Vec<Source<'_>> {
        let alarm = self.alarm.iter().map(|alarm| Source::read(alarm.as_fd()));
        let zone = self.zone.iter().map(|(watch, _)| Source::read(watch.as_fd()));
        alarm.chain(zone).collect()
    }

    /// What there is to hear, once a wait found one of the sources readable.
    pub(super) fn heard(&mut self) -> ClockHeard {
        let mut heard = ClockHeard::default();
        match self.alarm.as_ref().map(Alarm::heard) {
            None | Some(Ok(Rang::No)) => {}
            Some(Ok(rang)) => {
                self.set_to = None;
                heard.set = rang == Rang::ClockSet;
            }
            Some(Err(error)) => {
                log::info(format_args!("the alarm of the clock failed: {error}"));
                self.alarm = None;
            }
        }
        let Some((watch, link)) = &self.zone else { return heard };
        match watch.changes() {
            Ok(changes) => {
                heard.zone = changes.iter().any(|change| match change {
                    Changed::Of(_, name) => name.as_ref() == Some(link),
                    Changed::Any => true,
                    Changed::Written(_) | Changed::Ended(_) => false,
                });
            }
            Err(error) => {
                log::info(format_args!("the time zone is no longer watched: {error}"));
                self.zone = None;
            }
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use sysapi::poll::wait_readable;

    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    /// A folder with the link that names the zone, gone with the test.
    struct Settings(PathBuf);

    impl Settings {
        fn new(name: &str) -> Settings {
            let path = std::env::temp_dir().join(format!("clock-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            symlink("Europe/Paris", path.join("localtime")).unwrap();
            Settings(path)
        }

        fn watch(&self) -> ClockWatch {
            ClockWatch::new(&self.0.join("localtime"))
        }
    }

    impl Drop for Settings {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_zone_put_in_the_place_of_the_last_is_heard_and_another_setting_is_not() {
        let settings = Settings::new("zone");
        let mut clock = settings.watch();
        assert_eq!(clock.sources().len(), 2);
        fs::write(settings.0.join("hostname"), "desk").unwrap();
        assert_eq!(clock.heard(), ClockHeard::default());
        symlink("Asia/Tokyo", settings.0.join("localtime.new")).unwrap();
        fs::rename(settings.0.join("localtime.new"), settings.0.join("localtime")).unwrap();
        assert_eq!(clock.heard(), ClockHeard { zone: true, set: false });
        assert_eq!(clock.heard(), ClockHeard::default());
    }

    #[test]
    fn the_alarm_rings_at_its_moment_and_can_be_set_to_it_again() {
        let mut clock = ClockWatch::new(Path::new("/nowhere/localtime"));
        assert_eq!(clock.sources().len(), 1, "a zone nobody can watch leaves the alarm");
        let moment = DateTime::now().checked_add(Duration::from_millis(20)).unwrap();
        for _ in 0..2 {
            assert!(!clock.set_to(moment));
            assert_eq!(clock.set_to, Some(moment));
            assert!(wait_readable(clock.alarm.as_ref().unwrap(), LONG).unwrap());
            // It came by itself: the clock was not set.
            assert_eq!(clock.heard(), ClockHeard::default());
            assert_eq!(clock.set_to, None);
        }
    }
}
