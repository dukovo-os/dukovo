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
//! the language, and the hour cycle from their settings, as does the order
//! of a date in digits where it is not the language's.

use fluent_bundle::types::FluentType;
use fluent_bundle::{FluentArgs, FluentValue};
use icu_datetime::fieldsets::{E, M, MD, MDE, T, YM, YMD, YMDE, YMDET, YMDT};
use icu_datetime::input::{Date, DateTime, Time};
use icu_datetime::options::{Alignment, Length, YearStyle};
use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames, WeekdayNameLength};
use icu_datetime::preferences::HourCycle as IcuHourCycle;
use icu_datetime::{
    DateTimeFormatter, DateTimeFormatterPreferences, FormattedDateTime, NoCalendarFormatter,
};
use intl_memoizer::{IntlLangMemoizer, Memoizable};
use jiff::Timestamp;
use std::borrow::Cow;
use std::ops::Range;
use unic_langid::LanguageIdentifier;
use writeable::{Part, PartsWrite, TryWriteable, Writeable};

use super::locale::{NoData, locale_of, writing};
use crate::Text;
use crate::time::settings::{DateOrder, time_settings};
use crate::time::{Date as Day, HourCycle, Time as TimeOfDay, TimeZone, Weekday};

/// Says how long [`date`] writes a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DateStyle {
    /// Digits only: `12/9/26` in the United States.
    Short,
    /// Digits only, with the whole year: `12/9/2026`.
    Digits,
    /// With the month abbreviated: `Dec 9, 2026`.
    Medium,
    /// With the month in full: `December 9, 2026`.
    Long,
    /// With the weekday too: `Wednesday, December 9, 2026`.
    Full,
}

/// Says how long [`weekday`] writes a day of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Width {
    /// As short as the language has it, one letter in most: `W`. Two days
    /// can have the same, so only beside the others of a week.
    Narrow,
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

/// Writes a day in the person's language and calendar, as `style` says.
#[must_use]
pub fn date(day: Day, style: DateStyle) -> Text {
    let id = match style {
        DateStyle::Short => "dukui-format-date-short",
        DateStyle::Digits => "dukui-format-date-digits",
        DateStyle::Medium => "dukui-format-date-medium",
        DateStyle::Long => "dukui-format-date-long",
        DateStyle::Full => "dukui-format-date-full",
    };
    Text::message(id).arg("when", midnight_utc(day))
}

/// Writes a time of day in the person's language and hour cycle: `3:30 PM`
/// or `15:30`. Seconds are left out.
#[must_use]
pub fn time(time: TimeOfDay) -> Text {
    let since_midnight = i64::from(time.seconds()) * MILLISECONDS_IN_SECOND;
    Text::message("dukui-format-time").arg("when", since_midnight)
}

/// Writes the time as [`time`] does, with the seconds: `3:30:05 PM`, for a clock that shows them.
#[must_use]
pub fn time_with_seconds(time: TimeOfDay) -> Text {
    let since_midnight = i64::from(time.seconds()) * MILLISECONDS_IN_SECOND;
    Text::message("dukui-format-time-seconds").arg("when", since_midnight)
}

/// Writes the month, abbreviated, and the day of `day`: `Dec 9`, where the year
/// goes without saying.
#[must_use]
pub fn month_day(day: Day) -> Text {
    Text::message("dukui-format-month-day").arg("when", midnight_utc(day))
}

/// Writes a day of the week by itself, as `width` says.
#[must_use]
pub fn weekday(weekday: Weekday, width: Width) -> Text {
    let id = match width {
        Width::Narrow => "dukui-format-weekday-narrow",
        Width::Short => "dukui-format-weekday-short",
        Width::Long => "dukui-format-weekday-long",
    };
    let day = DAYS_TO_FIRST_MONDAY + i64::from(weekday.days_from_monday());
    Text::message(id).arg("when", day * MILLISECONDS_IN_DAY)
}

/// Writes the month and year of `day`: `December 2026`.
#[must_use]
pub fn month_year(day: Day) -> Text {
    Text::message("dukui-format-month-year").arg("when", midnight_utc(day))
}

/// Writes the month of `day` alone, where the year is plain: `December`.
#[must_use]
pub fn month(day: Day) -> Text {
    Text::message("dukui-format-month").arg("when", midnight_utc(day))
}

/// Writes the month and day of `day` without its year, for a day of this
/// year: `December 9`.
#[must_use]
pub fn long_month_day(day: Day) -> Text {
    Text::message("dukui-format-month-day-long").arg("when", midnight_utc(day))
}

/// As [`long_month_day`], with the weekday: `Wednesday, December 9`.
#[must_use]
pub fn full_month_day(day: Day) -> Text {
    Text::message("dukui-format-month-day-full").arg("when", midnight_utc(day))
}

/// What a `DATETIME` call shows of its instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Shape {
    Date(DateStyle),
    DateAndTime(DateStyle, Precision),
    Time(Precision),
    Weekday(Width),
    Month,
    MonthYear,
    MonthDay(Width),
    MonthDayWithWeekday,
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
    order: Option<DateOrder>,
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
            order: settings.date_order(),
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

/// The shape the options of a `DATETIME` call ask for: a style of date and
/// of time, a weekday alone or before a month and day, a year, month and day
/// in digits, a month alone or with its year, or a month and day.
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
    let (month, day) = (named(options, "month"), named(options, "day"));
    if let Some(width) = named(options, "weekday") {
        return match (width, month, day) {
            ("long", Some("long"), Some(_)) => Some(Shape::MonthDayWithWeekday),
            ("long", None, None) => Some(Shape::Weekday(Width::Long)),
            ("short", None, None) => Some(Shape::Weekday(Width::Short)),
            ("narrow", None, None) => Some(Shape::Weekday(Width::Narrow)),
            _ => None,
        };
    }
    match (named(options, "year"), month, day) {
        (Some(_), Some("numeric"), Some(_)) => Some(Shape::Date(DateStyle::Digits)),
        (_, Some("long"), Some(_)) => Some(Shape::MonthDay(Width::Long)),
        (_, Some(_), Some(_)) => Some(Shape::MonthDay(Width::Short)),
        (Some(_), Some(_), None) => Some(Shape::MonthYear),
        (None, Some(_), None) => Some(Shape::Month),
        _ => None,
    }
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
            .with_try_get::<Ordered, _, _>((self.shape, self.hour_cycle, self.order), |formatter| {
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
    /// The shortest names of the days of the week, Monday's first.
    NarrowWeekday([String; 7]),
    Month(DateTimeFormatter<M>),
    MonthYear(DateTimeFormatter<YM>),
    MonthDay(DateTimeFormatter<MD>),
    MonthDayWithWeekday(DateTimeFormatter<MDE>),
}

/// How ICU calls `width`.
fn length_of(width: Width) -> Length {
    match width {
        Width::Long => Length::Long,
        Width::Short => Length::Medium,
        Width::Narrow => Length::Short,
    }
}

/// The shortest names of the days of the week, Monday's first, which no
/// length of ICU's formatters gives.
fn narrow_weekdays(preferences: DateTimeFormatterPreferences) -> Option<[String; 7]> {
    let mut names = FixedCalendarDateTimeNames::<_, E>::new_without_number_formatting(preferences);
    names.include_weekday_names(WeekdayNameLength::StandaloneNarrow).ok()?;
    let pattern = DateTimePattern::try_from_pattern_str("ccccc").ok()?;
    let formatter = names.with_pattern_unchecked(&pattern);
    // A week that begins with a Monday.
    let days = [7, 8, 9, 10, 11, 12, 13].map(|day| Date::try_new_gregorian(2026, 12, day));
    let shown = days.into_iter().map(|day| {
        let shown = formatter.format(&day.ok()?).try_write_to_string().ok()?.into_owned();
        Some(shown)
    });
    shown.collect::<Option<Vec<_>>>()?.try_into().ok()
}

/// What [`written_with_parts`] writes: a day, a day without its year, or a
/// time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// A day as [`date`] writes it in this style.
    Date(Day, DateStyle),
    /// A day as [`month_day`] writes it.
    MonthDay(Day),
    /// A time of day, with its seconds if the flag says so.
    Time(TimeOfDay, bool),
}

/// A date or a time written out, and where in it each of its parts stands, as
/// ICU4X's formatter says: `year`, `month`, `day`, `hour`, `minute`,
/// `second` and `dayPeriod`.
#[derive(Debug, Default)]
pub(crate) struct Written {
    pub(crate) text: String,
    pub(crate) parts: Vec<(Range<usize>, &'static str)>,
}

impl std::fmt::Write for Written {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.text.push_str(text);
        Ok(())
    }
}

impl PartsWrite for Written {
    type SubPartsWrite = Written;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Written) -> std::fmt::Result,
    ) -> std::fmt::Result {
        let start = self.text.len();
        write(self)?;
        // The digits inside a field are parts of the decimal formatter's own.
        if part.category == "datetime" {
            self.parts.push((start..self.text.len(), part.value));
        }
        Ok(())
    }
}

/// `wanted` written in `language` and `hour_cycle`, with the places of its
/// parts, for a control that edits them one by one. None where ICU4X has no
/// data for the language.
pub(crate) fn written_with_parts(
    language: &LanguageIdentifier,
    hour_cycle: HourCycle,
    wanted: Wanted,
) -> Option<Written> {
    let (shape, day, time) = match wanted {
        Wanted::Date(day, style) => (Shape::Date(style), day, TimeOfDay::MIDNIGHT),
        Wanted::MonthDay(day) => (Shape::MonthDay(Width::Short), day, TimeOfDay::MIDNIGHT),
        Wanted::Time(time, seconds) => {
            let precision = if seconds { Precision::Second } else { Precision::Minute };
            (Shape::Time(precision), Day::new(1970, 1, 1)?, time)
        }
    };
    let mut preferences = DateTimeFormatterPreferences::from(&locale_of(language));
    preferences.hour_cycle = Some(match hour_cycle {
        HourCycle::H12 => IcuHourCycle::H12,
        HourCycle::H23 => IcuHourCycle::H23,
    });
    let formatter = Formatter::new(preferences, shape)?;
    let moment = Moment {
        shape,
        hour_cycle,
        order: None,
        year: day.year(),
        month: day.month(),
        day: day.day(),
        hour: time.hour(),
        minute: time.minute(),
        second: time.second(),
    };
    let mut written = Written::default();
    formatter.formatted(&moment)?.write_to_parts(&mut written).ok()?;
    Some(written)
}

/// A formatter, and the order the person writes a date in digits in.
struct Ordered {
    formatter: Formatter,
    order: Option<DateOrder>,
    /// The year in full, the month and the day in two digits each, in the
    /// language's calendar and numerals, for a date with the year first.
    digits: Option<DateTimeFormatter<YMD>>,
}

impl Memoizable for Ordered {
    type Args = (Shape, HourCycle, Option<DateOrder>);
    type Error = NoData;

    fn construct(
        language: LanguageIdentifier,
        (shape, hour_cycle, order): (Shape, HourCycle, Option<DateOrder>),
    ) -> Result<Ordered, NoData> {
        let mut preferences = DateTimeFormatterPreferences::from(&locale_of(&writing(language)));
        preferences.hour_cycle = Some(match hour_cycle {
            HourCycle::H12 => IcuHourCycle::H12,
            HourCycle::H23 => IcuHourCycle::H23,
        });
        let digits = (order == Some(DateOrder::Year)).then(|| {
            let fields = YMD::short().with_year_style(YearStyle::Full);
            DateTimeFormatter::try_new(preferences, fields.with_alignment(Alignment::Column))
        });
        let digits = digits.transpose().map_err(|_| NoData)?;
        let formatter = Formatter::new(preferences, shape).ok_or(NoData)?;
        Ok(Ordered { formatter, order, digits })
    }
}

impl Ordered {
    /// `moment` as the formatter writes it, its date in the person's order
    /// if it is in digits. A date with the month's name is as the language
    /// has it, which no other order reads right in.
    fn show(&self, moment: &Moment) -> Option<String> {
        let (text, pattern) = self.formatter.show(moment, self.order.is_some())?;
        let Some((order, pattern)) = self.order.zip(pattern) else { return Some(text) };
        let reordered = || {
            let digits = match &self.digits {
                Some(digits) => {
                    let day = Date::try_new_iso(moment.year, moment.month, moment.day).ok()?;
                    let digits = digits.format(&day);
                    Some((digits.to_string(), digits.pattern().to_string()))
                }
                None => None,
            };
            in_order(order, &text, &pattern, digits.as_ref())
        };
        Some(reordered().unwrap_or(text))
    }
}

/// Where the year, the month and the day are in `text`, which a formatter
/// wrote by `pattern`, a pattern of Unicode's (UTS 35): each field of the
/// pattern whose value is a number is a run of digits in the text. None
/// where the text has not a year, a month and a day, each in digits.
fn date_in(text: &str, pattern: &str) -> Option<[Range<usize>; 3]> {
    let mut fields: Vec<(char, usize)> = Vec::new();
    let (mut quoted, mut before) = (false, ' ');
    for letter in pattern.chars() {
        if letter == '\'' {
            quoted = !quoted;
        } else if !quoted && letter.is_ascii_alphabetic() {
            match fields.last_mut().filter(|_| letter == before) {
                Some((_, count)) => *count += 1,
                None => fields.push((letter, 1)),
            }
        }
        before = letter;
    }
    // Three letters of a month or more are its name.
    if fields.iter().any(|(letter, count)| "ML".contains(*letter) && *count > 2) {
        return None;
    }
    fields.retain(|(letter, _)| "yuMLdhHkKms".contains(*letter));
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (at, digit) in text.char_indices().filter(|(_, letter)| letter.is_numeric()) {
        let end = at + digit.len_utf8();
        match runs.last_mut().filter(|run| run.end == at) {
            Some(run) => run.end = end,
            None => runs.push(at..end),
        }
    }
    if runs.len() != fields.len() {
        return None;
    }
    let run_of = |letters: &str| {
        let at = fields.iter().position(|(letter, _)| letters.contains(*letter))?;
        Some(runs[at].clone())
    };
    Some([run_of("yu")?, run_of("ML")?, run_of("d")?])
}

/// `text`, which a formatter wrote by `pattern`, with its date in `order`:
/// the numbers change places and what stands between them stays. A year
/// that goes first is as ISO 8601 writes the date, from `digits`, the date
/// alone with its pattern. None where the date is in that order already, or
/// is not in digits alone: 2026年12月9日 reads in its own order only.
fn in_order(
    order: DateOrder,
    text: &str,
    pattern: &str,
    digits: Option<&(String, String)>,
) -> Option<String> {
    let [year, month, day] = date_in(text, pattern)?;
    let mut places = [year.clone(), month.clone(), day.clone()];
    places.sort_by_key(|place| place.start);
    let fields = match order {
        DateOrder::Month => [month, day, year],
        DateOrder::Day => [day, month, year],
        DateOrder::Year => [year, month, day],
    };
    if fields == places {
        return None;
    }
    let [first, second, third] = &places;
    if text[first.end..third.start].chars().any(char::is_alphabetic) {
        return None;
    }
    let (before, after) = (&text[..first.start], &text[third.end..]);
    if order == DateOrder::Year {
        let (digits, pattern) = digits?;
        let [year, month, day] = date_in(digits, pattern)?.map(|field| &digits[field]);
        return Some(format!("{before}{year}-{month}-{day}{after}"));
    }
    let [one, two, three] = fields.map(|field| &text[field]);
    let between = (&text[first.end..second.start], &text[second.end..third.start]);
    Some([before, one, between.0, two, between.1, three, after].concat())
}

impl Formatter {
    fn new(preferences: DateTimeFormatterPreferences, shape: Shape) -> Option<Formatter> {
        let day = |style| match style {
            DateStyle::Short => YMD::short(),
            DateStyle::Digits => YMD::short().with_year_style(YearStyle::Full),
            DateStyle::Medium => YMD::medium(),
            DateStyle::Long | DateStyle::Full => YMD::long(),
        };
        Some(match shape {
            Shape::Date(DateStyle::Full) => Formatter::DateWithWeekday(
                DateTimeFormatter::try_new(preferences, YMDE::for_length(Length::Long)).ok()?,
            ),
            Shape::Date(style) => {
                Formatter::Date(DateTimeFormatter::try_new(preferences, day(style)).ok()?)
            }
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
                let fields = day(style);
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
            Shape::Weekday(Width::Narrow) => {
                Formatter::NarrowWeekday(narrow_weekdays(preferences)?)
            }
            Shape::Weekday(width) => {
                let fields = E::for_length(length_of(width));
                Formatter::Weekday(DateTimeFormatter::try_new(preferences, fields).ok()?)
            }
            Shape::Month => {
                Formatter::Month(DateTimeFormatter::try_new(preferences, M::long()).ok()?)
            }
            Shape::MonthYear => {
                Formatter::MonthYear(DateTimeFormatter::try_new(preferences, YM::long()).ok()?)
            }
            Shape::MonthDay(width) => {
                let fields = MD::for_length(length_of(width));
                Formatter::MonthDay(DateTimeFormatter::try_new(preferences, fields).ok()?)
            }
            Shape::MonthDayWithWeekday => Formatter::MonthDayWithWeekday(
                DateTimeFormatter::try_new(preferences, MDE::long()).ok()?,
            ),
        })
    }

    /// `moment` as this formatter writes it, and the pattern it wrote it
    /// by if that is `asked`.
    fn show(&self, moment: &Moment, asked: bool) -> Option<(String, Option<String>)> {
        if let Formatter::NarrowWeekday(names) = self {
            let day = Date::try_new_iso(moment.year, moment.month, moment.day).ok()?;
            let monday = Date::try_new_iso(2026, 12, 7).ok()?;
            let since = day.to_rata_die() - monday.to_rata_die();
            return Some((names[since.rem_euclid(7) as usize].clone(), None));
        }
        let shown = self.formatted(moment)?;
        Some((shown.to_string(), asked.then(|| shown.pattern().to_string())))
    }

    /// `moment`, to be written out, if ICU's formatters write its shape.
    fn formatted(&self, moment: &Moment) -> Option<FormattedDateTime<'_>> {
        let day = Date::try_new_iso(moment.year, moment.month, moment.day).ok()?;
        let time = Time::try_new(moment.hour, moment.minute, moment.second, 0).ok()?;
        let both = DateTime { date: day, time };
        let shown = match self {
            // ICU has no formatter for these: `show` takes the name itself.
            Formatter::NarrowWeekday(_) => return None,
            Formatter::Date(formatter) => formatter.format(&day),
            Formatter::DateWithWeekday(formatter) => formatter.format(&day),
            Formatter::DateAndTime(formatter) => formatter.format(&both),
            Formatter::DateWithWeekdayAndTime(formatter) => formatter.format(&both),
            Formatter::Time(formatter) => formatter.format(&time),
            Formatter::Weekday(formatter) => formatter.format(&day),
            Formatter::Month(formatter) => formatter.format(&day),
            Formatter::MonthYear(formatter) => formatter.format(&day),
            Formatter::MonthDay(formatter) => formatter.format(&day),
            Formatter::MonthDayWithWeekday(formatter) => formatter.format(&day),
        };
        Some(shown)
    }
}
