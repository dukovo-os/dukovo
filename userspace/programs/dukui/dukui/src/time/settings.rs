// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's choices about time (`system::time_settings()`), and the
//! day and the instant a view reads (`system::today()`, `system::now()`).
//!
//! The window host reports the settings with [`report`], as the window
//! server tells them; until it does, the person has the hour cycle and
//! first day of ISO 8601, the metric system and degrees Celsius. The zone
//! is the one `/system/settings/localtime` links to. A test sets its own
//! for its thread, which win over those reported.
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

use dukui_platform::{Measurement as ToldMeasurement, Temperature as ToldTemperature};

use super::{Date, DateTime, ParseError, Time, TimeZone, Weekday};

/// The link that names the person's time zone, a file in the time zone
/// folder.
pub(crate) const LOCALTIME: &str = "/system/settings/localtime";

/// Says how a clock counts the hours of a day.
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

/// Says which system of measurement the person uses.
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

/// Says which unit the person reads temperatures in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Temperature {
    /// Degrees Celsius.
    Celsius,
    /// Degrees Fahrenheit.
    Fahrenheit,
}

/// The order of the year, the month and the day in a date in digits, by
/// what goes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DateOrder {
    /// 12/9/2026 on the ninth of December.
    Month,
    /// 9/12/2026.
    Day,
    /// 2026-12-09.
    Year,
}

/// The person's choices about time and units, from Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSettings {
    hour_cycle: HourCycle,
    first_day: Weekday,
    /// The order of a date in digits, where it is not the one of the
    /// locale dates are written in.
    date_order: Option<DateOrder>,
    zone: TimeZone,
    measurement: Measurement,
    temperature: Temperature,
    /// Whether sizes of data count in steps of 1,024.
    binary_sizes: bool,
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

    /// The order the person writes a date in digits in, which
    /// `format::date` follows, if it is not their locale's.
    pub(crate) fn date_order(self) -> Option<DateOrder> {
        self.date_order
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

    /// Whether the person counts sizes of data in steps of 1,024, as in
    /// "1 MiB", and not of 1,000, as `format::bytes` and `format::file_size`
    /// then do.
    #[must_use]
    pub fn binary_sizes(self) -> bool {
        self.binary_sizes
    }

    /// How many of one unit of data make the next.
    pub(crate) fn size_step(self) -> f64 {
        if self.binary_sizes { 1024.0 } else { 1000.0 }
    }
}

impl Default for TimeSettings {
    fn default() -> TimeSettings {
        TimeSettings {
            zone: *SYSTEM_ZONE.read().unwrap_or_else(PoisonError::into_inner),
            ..reported()
        }
    }
}

/// The choices of a person nothing is reported of: those of ISO 8601, with
/// the week of the United States, whose English DukUI writes in then.
const UNREPORTED: TimeSettings = TimeSettings {
    hour_cycle: HourCycle::H23,
    first_day: Weekday::Sunday,
    date_order: None,
    zone: TimeZone::UTC,
    measurement: Measurement::Metric,
    temperature: Temperature::Celsius,
    binary_sizes: false,
};

/// What was last reported, for every thread of the process: a task off the
/// UI thread reads the settings too. The zone in it is not the person's.
#[cfg(not(any(test, feature = "testing")))]
static REPORTED: RwLock<TimeSettings> = RwLock::new(UNREPORTED);

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// What was last reported on this thread: the tests of a program run
    /// beside one another, each with a person of its own.
    static REPORTED: std::cell::Cell<TimeSettings> = const { std::cell::Cell::new(UNREPORTED) };
}

#[cfg(not(any(test, feature = "testing")))]
fn reported() -> TimeSettings {
    *REPORTED.read().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(any(test, feature = "testing"))]
fn reported() -> TimeSettings {
    REPORTED.get()
}

/// The locale of `formats`, the tag of the person's formats, and the
/// extensions that follow it, with the hyphen before them: `en-US` and
/// `-u-hc-h12`. A part of one letter begins the first of them.
pub(crate) fn locale_and_extensions(formats: &str) -> (&str, &str) {
    let mut read = 0;
    for part in formats.split('-') {
        if part.len() == 1 && read > 0 {
            return formats.split_at(read - 1);
        }
        read += part.len() + 1;
    }
    (formats, "")
}

/// What the extensions of `formats` say of the clock, the week, the date and
/// sizes: `hc` and `fw` of the locale extension `u`, and for private use,
/// after `x`, the order of a date and `kib` for sizes in steps of 1,024,
/// which have no key of their own there (dukovo-look(7)). What they leave out, or say in words not known here,
/// is as nothing is reported of it, but for a week: elsewhere than in the
/// United States it is that of ISO 8601, which starts on Monday.
fn extended(formats: &str) -> TimeSettings {
    let locale = locale_and_extensions(formats).0;
    let american = ["", "en", "en-US"].iter().any(|tag| locale.eq_ignore_ascii_case(tag));
    let first_day = if american { Weekday::Sunday } else { Weekday::Monday };
    let mut settings = TimeSettings { first_day, ..UNREPORTED };
    let (mut extension, mut key) = (String::new(), String::new());
    let extensions = locale_and_extensions(formats).1.to_ascii_lowercase();
    for part in extensions.split('-').filter(|part| !part.is_empty()) {
        if part.len() == 1 && extension != "x" {
            part.clone_into(&mut extension);
            key.clear();
            continue;
        }
        match (extension.as_str(), key.as_str(), part) {
            ("x", _, "mdy") => settings.date_order = Some(DateOrder::Month),
            ("x", _, "dmy") => settings.date_order = Some(DateOrder::Day),
            ("x", _, "ymd") => settings.date_order = Some(DateOrder::Year),
            ("x", _, "kib") => settings.binary_sizes = true,
            ("u", _, part) if part.len() == 2 => part.clone_into(&mut key),
            ("u", "hc", "h11" | "h12") => settings.hour_cycle = HourCycle::H12,
            ("u", "hc", "h23" | "h24") => settings.hour_cycle = HourCycle::H23,
            ("u", "fw", "mon") => settings.first_day = Weekday::Monday,
            ("u", "fw", "tue") => settings.first_day = Weekday::Tuesday,
            ("u", "fw", "wed") => settings.first_day = Weekday::Wednesday,
            ("u", "fw", "thu") => settings.first_day = Weekday::Thursday,
            ("u", "fw", "fri") => settings.first_day = Weekday::Friday,
            ("u", "fw", "sat") => settings.first_day = Weekday::Saturday,
            ("u", "fw", "sun") => settings.first_day = Weekday::Sunday,
            _ => {}
        }
    }
    settings
}

/// Has the person's choices be what the window server tells: the tag of
/// their `formats` with its extensions, and their units. The next batch
/// finds the difference, and has every view built again.
pub(crate) fn report(formats: &str, measurement: ToldMeasurement, temperature: ToldTemperature) {
    let told = TimeSettings {
        measurement: match measurement {
            ToldMeasurement::Metric => Measurement::Metric,
            ToldMeasurement::Us => Measurement::Us,
            ToldMeasurement::Uk => Measurement::Uk,
        },
        temperature: match temperature {
            ToldTemperature::Celsius => Temperature::Celsius,
            ToldTemperature::Fahrenheit => Temperature::Fahrenheit,
        },
        ..extended(formats)
    };
    #[cfg(not(any(test, feature = "testing")))]
    {
        *REPORTED.write().unwrap_or_else(PoisonError::into_inner) = told;
    }
    #[cfg(any(test, feature = "testing"))]
    REPORTED.set(told);
}

/// The person's zone, as [`linked_zone`] last found it.
static SYSTEM_ZONE: LazyLock<RwLock<TimeZone>> = LazyLock::new(|| RwLock::new(linked_zone()));

/// Reads the person's zone again, after its link changed. The next batch
/// finds the difference.
pub(crate) fn reread_zone() {
    let zone = linked_zone();
    *SYSTEM_ZONE.write().unwrap_or_else(PoisonError::into_inner) = zone;
}

/// Has the person's zone be the one of the developer's computer, which has
/// no link where Dukovo has its own: for an app that runs alive there. The
/// pictures of a preview are in UTC, the same on every computer.
#[cfg(feature = "preview")]
pub(crate) fn follow_computer() {
    #[cfg(not(target_os = "radix"))]
    if let Some(zone) = iana_time_zone::get_timezone().ok().and_then(|name| TimeZone::named(&name))
    {
        *SYSTEM_ZONE.write().unwrap_or_else(PoisonError::into_inner) = zone;
    }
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

thread_local! {
    /// The settings a recording that is played has on this thread, which win
    /// over the process's.
    static GIVEN: std::cell::Cell<Option<TimeSettings>> = const { std::cell::Cell::new(None) };
}

/// Has this thread's settings be `settings`, or the process's again with
/// none.
pub(crate) fn give(settings: Option<TimeSettings>) {
    GIVEN.set(settings);
    #[cfg(any(test, feature = "testing"))]
    FOR_TEST.take();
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

/// Gives the person's choices about time and units
/// (`system::time_settings()`).
/// A view that reads them is built again when any of them changes.
#[must_use]
pub fn time_settings() -> TimeSettings {
    let settings = GIVEN.get().unwrap_or_default();
    #[cfg(any(test, feature = "testing"))]
    let settings = FOR_TEST.get().over(settings);
    settings
}

/// What a test has set by itself on its thread, which wins over what the
/// person's formats say; the rest still follows them.
#[cfg(any(test, feature = "testing"))]
#[derive(Clone, Copy, Default)]
struct ForTest {
    zone: Option<TimeZone>,
    hour_cycle: Option<HourCycle>,
    units: Option<(Measurement, Temperature)>,
    binary_sizes: Option<bool>,
    #[cfg(test)]
    first_day: Option<Weekday>,
}

#[cfg(any(test, feature = "testing"))]
impl ForTest {
    fn over(self, settings: TimeSettings) -> TimeSettings {
        let own = (settings.measurement, settings.temperature);
        let (measurement, temperature) = self.units.unwrap_or(own);
        TimeSettings {
            measurement,
            temperature,
            binary_sizes: self.binary_sizes.unwrap_or(settings.binary_sizes),
            zone: self.zone.unwrap_or(settings.zone),
            hour_cycle: self.hour_cycle.unwrap_or(settings.hour_cycle),
            #[cfg(test)]
            first_day: self.first_day.unwrap_or(settings.first_day),
            ..settings
        }
    }
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static FOR_TEST: std::cell::Cell<ForTest> = std::cell::Cell::default();
}

/// Gives the instant the current batch began (`system::now()`), the same for
/// every view of one frame; the clock's own where no app runs.
#[must_use]
pub fn now() -> DateTime {
    BATCH.with_borrow(|batch| batch.now).unwrap_or_else(DateTime::now)
}

/// Gives the person's local date (`system::today()`). A view that reads it is built
/// again when the day changes at midnight, and when the zone or the clock
/// changes.
#[must_use]
pub fn today() -> Date {
    now().date_in(time_settings().zone())
}

/// The days of the week that `day` is in (`system::week_of`), from the first
/// day of a week in the person's region: Sunday in the United States, Monday
/// in most of Europe.
///
/// ```
/// use dukui::prelude::*;
///
/// fn this_week(played: &[Date]) -> usize {
///     system::week_of(system::today()).filter(|day| played.contains(day)).count()
/// }
/// ```
pub fn week_of(day: Date) -> impl Iterator<Item = Date> {
    let first = day.start_of_week(time_settings().first_day());
    (0..7).map(move |on| first.plus_days(on))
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
    FOR_TEST.set(ForTest { zone: Some(zone), ..FOR_TEST.get() });
}

/// Sets the first day of the week a test sees on this thread.
#[cfg(test)]
pub(crate) fn set_first_day_for_test(first_day: Weekday) {
    FOR_TEST.set(ForTest { first_day: Some(first_day), ..FOR_TEST.get() });
}

/// Sets the hour cycle a test sees on this thread.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_hour_cycle_for_test(hour_cycle: HourCycle) {
    FOR_TEST.set(ForTest { hour_cycle: Some(hour_cycle), ..FOR_TEST.get() });
}

/// Sets the units of measurement and of temperature a test sees on this
/// thread.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_units_for_test(measurement: Measurement, temperature: Temperature) {
    FOR_TEST.set(ForTest { units: Some((measurement, temperature)), ..FOR_TEST.get() });
}

/// Sets whether a test sees sizes in steps of 1,024 on this thread.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_binary_sizes_for_test(binary: bool) {
    FOR_TEST.set(ForTest { binary_sizes: Some(binary), ..FOR_TEST.get() });
}

crate::recording::kept::own_variants!(HourCycle { H12, H23 });
crate::recording::kept::own_variants!(Measurement { Metric, Us, Uk });
crate::recording::kept::own_variants!(Temperature { Celsius, Fahrenheit });
crate::recording::kept::own_variants!(DateOrder { Month, Day, Year });
crate::recording::kept::own_variants!(Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday
});
crate::recording::kept::own_record!(TimeSettings {
    hour_cycle,
    first_day,
    date_order,
    zone,
    measurement,
    temperature,
    binary_sizes
});
