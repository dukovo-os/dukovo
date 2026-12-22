// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's choices about time (`system::time_settings()`), and the
//! day and the instant a view reads (`system::today()`, `system::now()`).
//!
//! The platform layer reports the settings with [`report`]; until it does,
//! the person has the hour cycle and first day of ISO 8601, the metric
//! system, degrees Celsius and the zone `/system/settings/localtime` links
//! to. A test sets its own for its thread, which win over the process's.
//!
//! The runtime calls [`begin_batch`] at the start of every batch. It notes
//! the instant the batch began, which `system::now()` gives to every view of
//! the frame, and says what changed since the last batch, in which case
//! every view is built again.

use std::cell::RefCell;
use std::fmt;
use std::str::FromStr;
use std::sync::{LazyLock, PoisonError, RwLock};
use std::time::Duration;

use super::{Date, DateTime, ParseError, Time, TimeZone, Weekday};

/// The link that names the person's time zone, a file in the time zone
/// folder.
pub(crate) const LOCALTIME: &str = "/system/settings/localtime";

/// How a clock counts the hours of a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HourCycle {
    /// Twelve hours, with AM and PM: 3:30 PM.
    H12,
    /// Twenty-four hours: 15:30.
    H23,
}

impl fmt::Display for HourCycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HourCycle::H12 => "H12",
            HourCycle::H23 => "H23",
        })
    }
}

impl FromStr for HourCycle {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<HourCycle, ParseError> {
        match text {
            "H12" => Ok(HourCycle::H12),
            "H23" => Ok(HourCycle::H23),
            _ => Err(ParseError::new("an hour cycle (H12 or H23)", text)),
        }
    }
}

as_text!(HourCycle, "an hour cycle, H12 or H23");

/// The system of measurement the person uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Measurement {
    /// Meters, grams and liters.
    Metric,
    /// The United States' feet, pounds and gallons.
    Us,
    /// The United Kingdom's miles and stones, with metric for the rest.
    Uk,
}

/// The unit the person reads temperatures in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Temperature {
    /// Degrees Celsius.
    Celsius,
    /// Degrees Fahrenheit.
    Fahrenheit,
}

/// The person's choices about time and units, from Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSettings {
    hour_cycle: HourCycle,
    first_day: Weekday,
    zone: TimeZone,
    measurement: Measurement,
    temperature: Temperature,
}

impl TimeSettings {
    /// Whether the person's clocks show 12 or 24 hours.
    #[must_use]
    pub fn hour_cycle(self) -> HourCycle {
        self.hour_cycle
    }

    /// The day the person's weeks start on.
    #[must_use]
    pub fn first_day(self) -> Weekday {
        self.first_day
    }

    /// The person's time zone.
    #[must_use]
    pub fn zone(self) -> TimeZone {
        self.zone
    }

    /// The system of measurement the person uses.
    #[must_use]
    pub fn measurement(self) -> Measurement {
        self.measurement
    }

    /// The unit the person reads temperatures in.
    #[must_use]
    pub fn temperature(self) -> Temperature {
        self.temperature
    }
}

impl Default for TimeSettings {
    fn default() -> TimeSettings {
        TimeSettings {
            hour_cycle: HourCycle::H23,
            first_day: Weekday::Monday,
            zone: *SYSTEM_ZONE.read().unwrap_or_else(PoisonError::into_inner),
            measurement: Measurement::Metric,
            temperature: Temperature::Celsius,
        }
    }
}

/// The person's zone, as [`linked_zone`] last found it.
static SYSTEM_ZONE: LazyLock<RwLock<TimeZone>> = LazyLock::new(|| RwLock::new(linked_zone()));

/// Reads the person's zone again, after its link changed. The next batch
/// finds the difference.
pub(crate) fn reread_zone() {
    let zone = linked_zone();
    *SYSTEM_ZONE.write().unwrap_or_else(PoisonError::into_inner) = zone;
}

/// The zone `LOCALTIME` links to, or UTC where the link names none this
/// process can load.
fn linked_zone() -> TimeZone {
    let Ok(target) = std::fs::read_link(LOCALTIME) else { return TimeZone::UTC };
    let target = target.to_string_lossy();
    let name = ["/system/resources/zoneinfo/", "/usr/share/zoneinfo/"]
        .into_iter()
        .find_map(|folder| target.strip_prefix(folder));
    name.and_then(TimeZone::named).unwrap_or(TimeZone::UTC)
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// The settings a test sets on this thread, which win over the process's.
    static TEST_SETTINGS: std::cell::Cell<Option<TimeSettings>> =
        const { std::cell::Cell::new(None) };
}

/// What the runtime of this thread knows of the batch it runs.
#[derive(Default)]
struct Batch {
    /// The instant the batch began.
    now: Option<DateTime>,
    /// The local day and the settings the last batch began with.
    seen: Option<(Date, TimeSettings)>,
}

thread_local! {
    static BATCH: RefCell<Batch> = RefCell::new(Batch::default());
}

/// The person's choices about time and units (`system::time_settings()`).
/// A view that reads them is built again when any of them changes.
#[must_use]
pub fn time_settings() -> TimeSettings {
    #[cfg(any(test, feature = "testing"))]
    if let Some(settings) = TEST_SETTINGS.get() {
        return settings;
    }
    TimeSettings::default()
}

/// The instant the current batch began (`system::now()`), the same for every
/// view of one frame; the clock's own where no app runs.
#[must_use]
pub fn now() -> DateTime {
    BATCH.with_borrow(|batch| batch.now).unwrap_or_else(DateTime::now)
}

/// The person's local date (`system::today()`). A view that reads it is built
/// again when the day changes at midnight, and when the zone or the clock
/// changes.
#[must_use]
pub fn today() -> Date {
    now().date_in(time_settings().zone())
}

/// How long after `now` the person's local day ends, which is when a view
/// that reads `today()` must be built again: the next midnight of the
/// person's zone, never less than a millisecond away, so a clock that reads
/// a hair early does not spin the loop.
pub(crate) fn until_midnight(now: DateTime) -> Duration {
    let zone = time_settings().zone();
    let next = now.date_in(zone).plus_days(1).at_in(Time::MIDNIGHT, zone);
    next.since(now).max(Duration::from_millis(1))
}

/// What differs between a batch and the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Began {
    /// The local day, if it is another.
    pub(crate) day: Option<Date>,
    /// The time zone is another.
    pub(crate) zone: bool,
    /// Another of the person's choices is.
    pub(crate) choices: bool,
}

impl Began {
    /// Whether anything a view may have read differs.
    pub(crate) fn changed(self) -> bool {
        self != Began::default()
    }
}

/// Notes that a batch began at `now`, and says what differs from the batch
/// before.
pub(crate) fn begin_batch(now: DateTime) -> Began {
    let settings = time_settings();
    let day = now.date_in(settings.zone());
    BATCH.with_borrow_mut(|batch| {
        batch.now = Some(now);
        let Some((last_day, last)) = batch.seen.replace((day, settings)) else {
            return Began::default();
        };
        let zone = last.zone != settings.zone;
        Began {
            day: (last_day != day).then_some(day),
            zone,
            choices: TimeSettings { zone: settings.zone, ..last } != settings,
        }
    })
}

/// Forgets the batches of a runtime that ended or began.
pub(crate) fn forget_batches() {
    BATCH.with_borrow_mut(|batch| *batch = Batch::default());
}

/// Sets the zone a test sees on this thread.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_zone_for_test(zone: TimeZone) {
    TEST_SETTINGS.set(Some(TimeSettings { zone, ..time_settings() }));
}

/// Sets the first day of the week a test sees on this thread.
#[cfg(test)]
pub(crate) fn set_first_day_for_test(first_day: Weekday) {
    TEST_SETTINGS.set(Some(TimeSettings { first_day, ..time_settings() }));
}

/// Sets the hour cycle a test sees on this thread.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_hour_cycle_for_test(hour_cycle: HourCycle) {
    TEST_SETTINGS.set(Some(TimeSettings { hour_cycle, ..time_settings() }));
}
