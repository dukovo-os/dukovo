// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dates, times of day and weekdays (`format::date`, `time`, `weekday` and
//! `month_year`), through ICU4X's date and time formatters.
//!
//! The formatters are messages that call Fluent's `DATETIME`, which takes
//! an instant as milliseconds since 1970 as Fluent's own does. A day or a
//! time of day has no zone, so its message passes the zone `UTC` and the
//! instant that reads as that day or time there; an instant leaves the zone
//! out, which is the person's. The person's calendar and numerals come from
//! the language, and the hour cycle from their settings.

use fluent_bundle::types::FluentType;
use fluent_bundle::{FluentArgs, FluentValue};
use icu_datetime::fieldsets::{E, T, YM, YMD, YMDE, YMDET, YMDT};
use icu_datetime::input::{Date, DateTime, Time};
use icu_datetime::options::Length;
use icu_datetime::preferences::HourCycle as IcuHourCycle;
use icu_datetime::{DateTimeFormatter, DateTimeFormatterPreferences, NoCalendarFormatter};
use intl_memoizer::{IntlLangMemoizer, Memoizable};
use jiff::Timestamp;
use std::borrow::Cow;
use unic_langid::LanguageIdentifier;

use super::locale::{NoData, locale_of, writing};
use crate::Text;
use crate::time::settings::time_settings;
use crate::time::{Date as Day, HourCycle, Time as TimeOfDay, TimeZone, Weekday};

/// How long [`date`] writes a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DateStyle {
    /// Digits only: `12/9/26` in the United States.
    Short,
    /// With the month abbreviated: `Dec 9, 2026`.
    Medium,
    /// With the month in full: `December 9, 2026`.
    Long,
    /// With the weekday too: `Wednesday, December 9, 2026`.
    Full,
}

/// How long [`weekday`] writes a day of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Width {
    /// Abbreviated: `Wed`.
    Short,
    /// In full: `Wednesday`.
    Long,
}

const MILLISECONDS_IN_SECOND: i64 = 1000;
const MILLISECONDS_IN_DAY: i64 = 86_400 * MILLISECONDS_IN_SECOND;
/// The days from 1970-01-01, a Thursday, to the Monday after it.
const DAYS_TO_FIRST_MONDAY: i64 = 4;

/// A day as the instant its midnight is in UTC, which `DATETIME` is given
/// with the zone `UTC` to show the day.
fn midnight_utc(day: Day) -> i64 {
    day.day_number() * MILLISECONDS_IN_DAY
}

/// A day in the person's language and calendar, as `style` says.
#[must_use]
pub fn date(day: Day, style: DateStyle) -> Text {
    let id = match style {
        DateStyle::Short => "dukui-format-date-short",
        DateStyle::Medium => "dukui-format-date-medium",
        DateStyle::Long => "dukui-format-date-long",
        DateStyle::Full => "dukui-format-date-full",
    };
    Text::message(id).arg("when", midnight_utc(day))
}

/// A time of day in the person's language and hour cycle: `3:30 PM` or
/// `15:30`. Seconds are left out.
#[must_use]
pub fn time(time: TimeOfDay) -> Text {
    let since_midnight = i64::from(time.seconds()) * MILLISECONDS_IN_SECOND;
    Text::message("dukui-format-time").arg("when", since_midnight)
}

/// A day of the week by itself, as `width` says.
#[must_use]
pub fn weekday(weekday: Weekday, width: Width) -> Text {
    let id = match width {
        Width::Short => "dukui-format-weekday-short",
        Width::Long => "dukui-format-weekday-long",
    };
    let day = DAYS_TO_FIRST_MONDAY + i64::from(weekday.days_from_monday());
    Text::message(id).arg("when", day * MILLISECONDS_IN_DAY)
}

/// The month and year of `day`: `December 2026`.
#[must_use]
pub fn month_year(day: Day) -> Text {
    Text::message("dukui-format-month-year").arg("when", midnight_utc(day))
}

/// What a `DATETIME` call shows of its instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Shape {
    Date(DateStyle),
    DateAndTime(DateStyle, Precision),
    Time(Precision),
    Weekday(Width),
    MonthYear,
}

/// Whether a time shows seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Precision {
    Minute,
    Second,
}

/// The year, month, day, hour, minute and second an instant shows in a
/// zone, which a `DATETIME` call computes where it reads the zone and the
/// language's formatter shows.
#[derive(Clone, Debug, PartialEq)]
struct Moment {
    shape: Shape,
    hour_cycle: HourCycle,
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

impl Moment {
    /// What `DATETIME` is called with: the instant as milliseconds, and the
    /// options that choose the shape, the zone and the hour cycle.
    fn of(milliseconds: f64, options: &FluentArgs) -> Option<Moment> {
        let settings = time_settings();
        let zone = match named(options, "timeZone") {
            Some(name) => TimeZone::named(name)?,
            None => settings.zone(),
        };
        let hour_cycle = match named(options, "hourCycle") {
            Some("h12") => HourCycle::H12,
            Some("h23") => HourCycle::H23,
            _ => settings.hour_cycle(),
        };
        let shape = shape_of(options)?;
        // Fluent numbers are floats; a millisecond count below 2^53 is exact.
        let instant = Timestamp::from_millisecond(milliseconds as i64).ok()?;
        let zoned = instant.to_zoned(zone.to_jiff());
        Some(Moment {
            shape,
            hour_cycle,
            year: i32::from(zoned.year()),
            month: zoned.month().cast_unsigned(),
            day: zoned.day().cast_unsigned(),
            hour: zoned.hour().cast_unsigned(),
            minute: zoned.minute().cast_unsigned(),
            second: zoned.second().cast_unsigned(),
        })
    }
}

/// The text option `key` of a `DATETIME` call.
fn named<'a>(options: &'a FluentArgs, key: &str) -> Option<&'a str> {
    options.iter().find_map(|(name, value)| match value {
        FluentValue::String(text) if name == key => Some(text.as_ref()),
        _ => None,
    })
}

/// The shape the options of a `DATETIME` call ask for: a style of date
/// and of time, a weekday alone, or a month and year.
fn shape_of(options: &FluentArgs) -> Option<Shape> {
    let date_style = named(options, "dateStyle").and_then(|style| match style {
        "short" => Some(DateStyle::Short),
        "medium" => Some(DateStyle::Medium),
        "long" => Some(DateStyle::Long),
        "full" => Some(DateStyle::Full),
        _ => None,
    });
    let precision = named(options, "timeStyle").map(|style| match style {
        "short" => Precision::Minute,
        _ => Precision::Second,
    });
    match (date_style, precision) {
        (Some(style), Some(precision)) => return Some(Shape::DateAndTime(style, precision)),
        (Some(style), None) => return Some(Shape::Date(style)),
        (None, Some(precision)) => return Some(Shape::Time(precision)),
        (None, None) => {}
    }
    if let Some(width) = named(options, "weekday") {
        return match width {
            "long" => Some(Shape::Weekday(Width::Long)),
            "short" => Some(Shape::Weekday(Width::Short)),
            _ => None,
        };
    }
    (named(options, "month").is_some() && named(options, "year").is_some())
        .then_some(Shape::MonthYear)
}

/// The `DATETIME` function: the instant it is given, to be shown in the
/// bundle's language. It gives its argument back when that is no instant
/// or the options name no shape, so a message with a mistake shows the
/// value it was given.
#[expect(non_snake_case, reason = "Fluent's function name")]
pub(crate) fn DATETIME<'a>(positional: &[FluentValue<'a>], named: &FluentArgs) -> FluentValue<'a> {
    let Some(first) = positional.first() else { return FluentValue::Error };
    let FluentValue::Number(milliseconds) = first else { return first.clone() };
    match Moment::of(milliseconds.value, named) {
        Some(moment) => FluentValue::Custom(Box::new(moment)),
        None => first.clone(),
    }
}

impl FluentType for Moment {
    fn duplicate(&self) -> Box<dyn FluentType + Send> {
        Box::new(self.clone())
    }

    fn as_string(&self, intls: &IntlLangMemoizer) -> Cow<'static, str> {
        let shown = intls
            .with_try_get::<Formatter, _, _>((self.shape, self.hour_cycle), |formatter| {
                formatter.show(self)
            })
            .ok()
            .flatten();
        // A moment the formatter cannot show is shown as ISO 8601 writes it.
        shown.unwrap_or_else(|| self.iso()).into()
    }

    fn as_string_threadsafe(
        &self,
        _intls: &intl_memoizer::concurrent::IntlLangMemoizer,
    ) -> Cow<'static, str> {
        self.iso().into()
    }
}

impl Moment {
    fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// A date and time formatter of one of the field sets `Shape` names.
enum Formatter {
    Date(DateTimeFormatter<YMD>),
    DateWithWeekday(DateTimeFormatter<YMDE>),
    DateAndTime(DateTimeFormatter<YMDT>),
    DateWithWeekdayAndTime(DateTimeFormatter<YMDET>),
    Time(NoCalendarFormatter<T>),
    Weekday(DateTimeFormatter<E>),
    MonthYear(DateTimeFormatter<YM>),
}

impl Memoizable for Formatter {
    type Args = (Shape, HourCycle);
    type Error = NoData;

    fn construct(
        language: LanguageIdentifier,
        (shape, hour_cycle): (Shape, HourCycle),
    ) -> Result<Formatter, NoData> {
        let mut preferences = DateTimeFormatterPreferences::from(&locale_of(&writing(language)));
        preferences.hour_cycle = Some(match hour_cycle {
            HourCycle::H12 => IcuHourCycle::H12,
            HourCycle::H23 => IcuHourCycle::H23,
        });
        Formatter::new(preferences, shape).ok_or(NoData)
    }
}

impl Formatter {
    fn new(preferences: DateTimeFormatterPreferences, shape: Shape) -> Option<Formatter> {
        let length = |style| match style {
            DateStyle::Short => Length::Short,
            DateStyle::Medium => Length::Medium,
            DateStyle::Long | DateStyle::Full => Length::Long,
        };
        Some(match shape {
            Shape::Date(DateStyle::Full) => Formatter::DateWithWeekday(
                DateTimeFormatter::try_new(preferences, YMDE::for_length(Length::Long)).ok()?,
            ),
            Shape::Date(style) => Formatter::Date(
                DateTimeFormatter::try_new(preferences, YMD::for_length(length(style))).ok()?,
            ),
            Shape::DateAndTime(DateStyle::Full, precision) => {
                let fields = YMDE::for_length(Length::Long);
                let fields = match precision {
                    Precision::Minute => fields.with_time_hm(),
                    Precision::Second => fields.with_time_hms(),
                };
                Formatter::DateWithWeekdayAndTime(
                    DateTimeFormatter::try_new(preferences, fields).ok()?,
                )
            }
            Shape::DateAndTime(style, precision) => {
                let fields = YMD::for_length(length(style));
                let fields = match precision {
                    Precision::Minute => fields.with_time_hm(),
                    Precision::Second => fields.with_time_hms(),
                };
                Formatter::DateAndTime(DateTimeFormatter::try_new(preferences, fields).ok()?)
            }
            Shape::Time(precision) => {
                let fields = match precision {
                    Precision::Minute => T::hm(),
                    Precision::Second => T::hms(),
                };
                Formatter::Time(NoCalendarFormatter::try_new(preferences, fields).ok()?)
            }
            Shape::Weekday(width) => {
                let length = match width {
                    Width::Long => Length::Long,
                    Width::Short => Length::Medium,
                };
                Formatter::Weekday(
                    DateTimeFormatter::try_new(preferences, E::for_length(length)).ok()?,
                )
            }
            Shape::MonthYear => {
                Formatter::MonthYear(DateTimeFormatter::try_new(preferences, YM::long()).ok()?)
            }
        })
    }

    /// `moment` as this formatter writes it.
    fn show(&self, moment: &Moment) -> Option<String> {
        let day = Date::try_new_iso(moment.year, moment.month, moment.day).ok()?;
        let time = Time::try_new(moment.hour, moment.minute, moment.second, 0).ok()?;
        let both = DateTime { date: day, time };
        Some(match self {
            Formatter::Date(formatter) => formatter.format(&day).to_string(),
            Formatter::DateWithWeekday(formatter) => formatter.format(&day).to_string(),
            Formatter::DateAndTime(formatter) => formatter.format(&both).to_string(),
            Formatter::DateWithWeekdayAndTime(formatter) => formatter.format(&both).to_string(),
            Formatter::Time(formatter) => formatter.format(&time).to_string(),
            Formatter::Weekday(formatter) => formatter.format(&day).to_string(),
            Formatter::MonthYear(formatter) => formatter.format(&day).to_string(),
        })
    }
}
