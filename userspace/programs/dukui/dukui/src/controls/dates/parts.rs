// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a date or a time field holds, as the parts the person edits: which
//! parts there are and where, what stepping and typing one gives, and how
//! pasted text reads. Nothing here draws or meets an event.
//!
//! The places of the parts are ICU4X's own (`format::date::written_with_parts`),
//! so their order and the words between them are the language's. When a part
//! is wrong or missing, compare `write` with what `written_with_parts` gives
//! for the same value.

use std::ops::{Range, RangeInclusive};
use std::str::FromStr;

use unic_langid::LanguageIdentifier;

use crate::Text;
use crate::controls::field::Glyphs;
use crate::format::{self, DateStyle, Wanted, written_with_parts};
use crate::i18n::Translations;
use crate::time::settings::time_settings;
use crate::time::{Date, HourCycle, Time};

/// One part of a date or a time, which the person edits by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Month,
    Day,
    Year,
    Hour,
    Minute,
    Second,
    /// Before or after noon.
    Period,
}

impl Part {
    fn of(name: &str) -> Option<Part> {
        Some(match name {
            "month" => Part::Month,
            "day" => Part::Day,
            "year" | "relatedYear" => Part::Year,
            "hour" => Part::Hour,
            "minute" => Part::Minute,
            "second" => Part::Second,
            "dayPeriod" => Part::Period,
            _ => return None,
        })
    }

    /// The message that names it to the screen reader.
    pub(super) fn name(self) -> Text {
        Text::message(match self {
            Part::Month => "dukui-date-month",
            Part::Day => "dukui-date-day",
            Part::Year => "dukui-date-year",
            Part::Hour => "dukui-date-hour",
            Part::Minute => "dukui-date-minute",
            Part::Second => "dukui-date-second",
            Part::Period => "dukui-date-period",
        })
    }
}

/// What a field holds: a day, a time of day, or the first and last day of a
/// range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Value {
    Date(Date),
    Time(Time),
    Range(Date, Date),
}

/// The days a field may hold.
pub(super) type Reach = Option<(Date, Date)>;

/// `date`, moved into `reach`.
pub(super) fn within(date: Date, reach: Reach) -> Date {
    match reach {
        Some((first, last)) => date.max(first).min(last),
        None => date,
    }
}

impl Value {
    /// Its day `end`: 0 for the only one or a range's first, 1 for its last.
    pub(super) fn date(self, end: usize) -> Option<Date> {
        match self {
            Value::Date(date) => Some(date),
            Value::Range(first, last) => Some(if end == 0 { first } else { last }),
            Value::Time(_) => None,
        }
    }

    /// It with day `end` set to `date`, moved into `reach`. The other end of
    /// a range comes along where the two would cross.
    pub(super) fn with_date(self, end: usize, date: Date, reach: Reach) -> Value {
        let date = within(date, reach);
        match self {
            Value::Date(_) => Value::Date(date),
            Value::Range(_, last) if end == 0 => Value::Range(date, last.max(date)),
            Value::Range(first, _) => Value::Range(first.min(date), date),
            time @ Value::Time(_) => time,
        }
    }

    /// The least and the most that `part` of day or time `end` can be.
    pub(super) fn limits(self, end: usize, part: Part, cycle: HourCycle) -> (u32, u32) {
        match part {
            Part::Month => (1, 12),
            Part::Day => (1, self.date(end).map_or(31, |date| u32::from(date.days_in_month()))),
            Part::Year => (1, 9999),
            Part::Hour if cycle == HourCycle::H12 => (1, 12),
            Part::Hour => (0, 23),
            Part::Minute | Part::Second => (0, 59),
            Part::Period => (0, 1),
        }
    }

    /// `part` of day or time `end` as a number, as the field shows it.
    pub(super) fn number(self, end: usize, part: Part, cycle: HourCycle) -> u32 {
        if let Value::Time(time) = self {
            let hour = u32::from(time.hour());
            return match part {
                Part::Hour if cycle == HourCycle::H12 => (hour + 11) % 12 + 1,
                Part::Hour => hour,
                Part::Minute => u32::from(time.minute()),
                Part::Second => u32::from(time.second()),
                Part::Period => hour / 12,
                _ => 0,
            };
        }
        let Some(date) = self.date(end) else { return 0 };
        match part {
            Part::Month => u32::from(date.month()),
            Part::Day => u32::from(date.day()),
            Part::Year => u32::try_from(date.year()).unwrap_or(0),
            _ => 0,
        }
    }

    /// It with `part` of day or time `end` set to `number`, taken into the
    /// part's limits. A day that a new month or year lacks becomes its last.
    pub(super) fn set(
        self,
        end: usize,
        part: Part,
        number: u32,
        cycle: HourCycle,
        reach: Reach,
    ) -> Value {
        let (least, most) = self.limits(end, part, cycle);
        let number = number.clamp(least, most);
        // Only a year is past it, and nothing reads this for one.
        let small = u8::try_from(number).unwrap_or(u8::MAX);
        if let Value::Time(time) = self {
            let (mut hour, mut minute, mut second) = (time.hour(), time.minute(), time.second());
            match part {
                Part::Hour if cycle == HourCycle::H12 => hour = hour / 12 * 12 + small % 12,
                Part::Hour => hour = small,
                Part::Minute => minute = small,
                Part::Second => second = small,
                Part::Period => hour = hour % 12 + 12 * small,
                _ => {}
            }
            return Value::Time(Time::new(hour, minute).with_second(second));
        }
        let Some(date) = self.date(end) else { return self };
        let moved = match part {
            Part::Month => date.plus_months(i32::from(small) - i32::from(date.month())),
            Part::Year => date.plus_months((number as i32 - date.year()) * 12),
            Part::Day => Date::new(date.year(), date.month(), small).unwrap_or(date),
            _ => date,
        };
        self.with_date(end, moved, reach)
    }

    /// It with day `end` put back to `day`, which its month or year lacked
    /// before, as far as the month of now has it.
    pub(super) fn with_day(self, end: usize, day: u8, reach: Reach) -> Value {
        let Some(date) = self.date(end) else { return self };
        let day = day.min(date.days_in_month());
        let date = Date::new(date.year(), date.month(), day).unwrap_or(date);
        self.with_date(end, date, reach)
    }

    /// It with `part` one more, or one less: a part goes around within its
    /// limits, but the year, which stops at them.
    pub(super) fn step(
        self,
        end: usize,
        part: Part,
        up: bool,
        cycle: HourCycle,
        reach: Reach,
    ) -> Value {
        let (least, most) = self.limits(end, part, cycle);
        let now = self.number(end, part, cycle);
        let next = match (up, part) {
            (true, Part::Year) => now + 1,
            (false, Part::Year) => now.saturating_sub(1),
            (true, _) if now >= most => least,
            (false, _) if now <= least => most,
            (true, _) => now + 1,
            (false, _) => now - 1,
        };
        self.set(end, part, next, cycle, reach)
    }

    /// The value in full words, as the screen reader reads it.
    pub(super) fn words(self, end: usize, seconds: bool) -> Text {
        match self {
            Value::Time(time) if seconds => format::time_with_seconds(time),
            Value::Time(time) => format::time(time),
            _ => format::date(self.date(end).unwrap_or_else(today), DateStyle::Full),
        }
    }
}

fn today() -> Date {
    crate::time::settings::today()
}

/// What a person has typed of a part that further digits may follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Typed {
    pub(super) number: u32,
    pub(super) digits: u32,
}

impl Typed {
    /// It with `digit` typed after it in a part that goes up to `most`, and
    /// whether the part is whole, as no further digit can follow. A digit
    /// that would pass `most` begins the part anew. A year takes four.
    pub(super) fn with(self, digit: u32, part: Part, most: u32) -> (Typed, bool) {
        let number = self.number * 10 + digit;
        let typed = if number > most {
            Typed { number: digit, digits: 1 }
        } else {
            Typed { number, digits: self.digits + 1 }
        };
        let width = most.ilog10() + 1;
        let whole = typed.digits >= width || (part != Part::Year && typed.number * 10 > most);
        (typed, whole)
    }
}

/// A part's place in what a field shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    /// 0, or 1 for a part of a range's last day.
    pub(super) end: usize,
    pub(super) part: Part,
    pub(super) range: Range<usize>,
}

/// What a field shows: its text, and the places of its parts in the order
/// the language reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) text: String,
    pub(super) slots: Vec<Slot>,
}

impl Shown {
    /// Its text with that of slot `index` replaced by `written`, the other
    /// places moved along.
    pub(super) fn with_typed(mut self, index: usize, written: &str) -> Shown {
        let Some(range) = self.slots.get(index).map(|slot| slot.range.clone()) else { return self };
        self.text.replace_range(range.clone(), written);
        let end = range.start + written.len();
        let moved = |at: usize| if at >= range.end { at - range.end + end } else { at };
        for slot in &mut self.slots {
            slot.range = moved(slot.range.start)..moved(slot.range.end);
        }
        self.slots[index].range = range.start..end;
        self
    }

    fn append(&mut self, written: format::Written, end: usize) {
        let at = self.text.len();
        self.text.push_str(&written.text);
        self.slots.extend(written.parts.into_iter().filter_map(|(range, name)| {
            Some(Slot { end, part: Part::of(name)?, range: range.start + at..range.end + at })
        }));
    }
}

/// What stands for the two days of a range in [`range_sentence`]: marks that
/// no text holds.
const FROM: char = '\u{1}';
const TO: char = '\u{2}';

/// The words around the two days of a range, which are the translator's, with
/// [`FROM`] and [`TO`] in the days' places.
fn range_sentence(words: &Translations) -> String {
    let (from, to) = (FROM.to_string(), TO.to_string());
    words.format(&Text::message("dukui-date-range").arg("from", from).arg("to", to))
}

/// What a field shows of `value` in `language`.
pub(super) fn write(
    value: Value,
    seconds: bool,
    words: &Translations,
    language: &LanguageIdentifier,
) -> Shown {
    let cycle = time_settings().hour_cycle();
    let write = |wanted| written_with_parts(language, cycle, wanted).unwrap_or_default();
    let mut shown = Shown::default();
    match value {
        Value::Date(date) => shown.append(write(Wanted::Date(date, DateStyle::Long)), 0),
        Value::Time(time) => shown.append(write(Wanted::Time(time, seconds)), 0),
        Value::Range(first, last) => {
            // Within this year the year goes without saying.
            let year = today().year();
            let near = first.year() == year && last.year() == year;
            let day = |date| {
                write(if near {
                    Wanted::MonthDay(date)
                } else {
                    Wanted::Date(date, DateStyle::Medium)
                })
            };
            let sentence = range_sentence(words);
            let mut rest = sentence.as_str();
            while let Some(at) = rest.find([FROM, TO]) {
                shown.text.push_str(&rest[..at]);
                let end = usize::from(rest[at..].starts_with(TO));
                shown.append(day(if end == 0 { first } else { last }), end);
                rest = &rest[at + 1..];
            }
            shown.text.push_str(rest);
        }
    }
    shown
}

/// What the parts that are words say: the months' names, and before and after
/// noon.
#[derive(Debug, Default)]
pub(super) struct Names {
    pub(super) months: Vec<String>,
    pub(super) periods: [String; 2],
}

impl Names {
    pub(super) fn of(words: &Translations, language: &LanguageIdentifier) -> Names {
        let months = (1..=12)
            .map(|month| {
                let day = Date::new(2026, month, 1).unwrap_or_else(today);
                words.format(&format::month(day))
            })
            .collect();
        let periods = [1, 13].map(|hour| {
            let wanted = Wanted::Time(Time::new(hour, 0), false);
            let written = written_with_parts(language, HourCycle::H12, wanted).unwrap_or_default();
            let period = written.parts.iter().find(|(_, name)| *name == "dayPeriod");
            period.map_or(String::new(), |(range, _)| written.text[range.clone()].to_owned())
        });
        Names { months, periods }
    }

    /// The next month after `after` whose name begins with `letter`, going
    /// around the year.
    pub(super) fn month_after(&self, letter: char, after: u32) -> Option<u32> {
        (1..=12)
            .map(|step| (after + step - 1) % 12 + 1)
            .find(|&month| begins(&self.months[month as usize - 1], letter))
    }

    /// Which of before and after noon begins with `letter`: 0 or 1.
    pub(super) fn period(&self, letter: char) -> Option<u32> {
        (0..2).find(|&half| begins(&self.periods[half], letter)).map(|half| half as u32)
    }
}

fn begins(name: &str, letter: char) -> bool {
    name.chars().next().is_some_and(|first| first.to_lowercase().eq(letter.to_lowercase()))
}

/// The longest text read as a pasted date or time.
const PASTED_MOST: usize = 100;

/// The numbers in `text`, each with how many digits wrote it: the person's
/// digits or ASCII ones. None when there are more than any date or time has.
fn numbers(text: &str, glyphs: &Glyphs) -> Option<Vec<(u32, usize)>> {
    let mut runs: Vec<(u32, usize)> = Vec::new();
    let mut in_run = false;
    for character in text.chars() {
        let Some(digit) = glyphs.digit(character) else {
            in_run = false;
            continue;
        };
        if !in_run {
            if runs.len() == 3 {
                return None;
            }
            runs.push((0, 0));
            in_run = true;
        }
        let run = runs.last_mut()?;
        run.0 = run.0.checked_mul(10)?.checked_add(digit)?;
        run.1 += 1;
    }
    Some(runs)
}

/// The order of the parts of a date in digits, as the person writes it.
fn digit_order(language: &LanguageIdentifier) -> Vec<Part> {
    use crate::time::settings::DateOrder;
    match time_settings().date_order() {
        Some(DateOrder::Month) => vec![Part::Month, Part::Day, Part::Year],
        Some(DateOrder::Day) => vec![Part::Day, Part::Month, Part::Year],
        Some(DateOrder::Year) => vec![Part::Year, Part::Month, Part::Day],
        None => {
            let probe = Date::new(2026, 3, 4).unwrap_or_else(today);
            let wanted = Wanted::Date(probe, DateStyle::Short);
            let written = written_with_parts(language, HourCycle::H23, wanted).unwrap_or_default();
            written.parts.iter().filter_map(|(_, name)| Part::of(name)).collect()
        }
    }
}

/// The year that `number`, written with `digits` digits, means: two digits
/// are of the century that puts them no more than twenty years ahead.
pub(super) fn year_of(number: u32, digits: usize) -> Option<i32> {
    let number = i32::try_from(number).ok()?;
    if digits > 2 {
        return Some(number);
    }
    let now = today().year();
    let near = now - now % 100 + number;
    Some(if near > now + 20 { near - 100 } else { near })
}

/// What each month is called in the text of a date, in lower case and with
/// its number: its name, and how the fields write it, since many languages
/// change the name beside a day ("prosinec", "23. prosince").
fn month_names(names: &Names, language: &LanguageIdentifier) -> Vec<(u8, String)> {
    let mut all = Vec::new();
    for (month, name) in (1..=12).zip(&names.months) {
        all.push((month, name.to_lowercase()));
        let day = Date::new(2026, month, 1).unwrap_or_else(today);
        let long = Wanted::Date(day, DateStyle::Long);
        for wanted in [long, Wanted::Date(day, DateStyle::Medium), Wanted::MonthDay(day)] {
            let written = written_with_parts(language, HourCycle::H23, wanted).unwrap_or_default();
            all.extend(
                (written.parts.iter().filter(|(_, part)| *part == "month"))
                    .map(|(range, _)| (month, written.text[range.clone()].to_lowercase())),
            );
        }
    }
    // Some languages write the month of a date in digits.
    all.retain(|(_, name)| name.chars().any(char::is_alphabetic));
    all
}

/// The month that `text`, which is in lower case, names, and where. The
/// longest name counts, since one month's can be in another's, as in
/// Chinese; else a word of its first three letters.
fn find_month(
    text: &str,
    names: &Names,
    language: &LanguageIdentifier,
) -> Option<(u8, Range<usize>)> {
    let places = |name: &str| -> Option<Range<usize>> {
        let mut places = text.match_indices(name).map(|(at, name)| at..at + name.len());
        places.find(|at| is_word(text, at))
    };
    let whole = month_names(names, language)
        .into_iter()
        .filter_map(|(month, name)| Some((month, places(&name)?)))
        .max_by_key(|(_, at)| at.len());
    if whole.is_some() {
        return whole;
    }
    text.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).find_map(|word| {
        let month = (1..=12).zip(&names.months).find_map(|(month, name)| {
            let short = name.to_lowercase().chars().take(3).eq(word.chars());
            short.then_some(month)
        })?;
        let at = text.find(word)?;
        Some((month, at..at + word.len()))
    })
}

/// The first character after the Latin scripts, all of which put something
/// between two words.
const AFTER_LATIN: char = '\u{370}';

/// Whether what is at `at` in `text` is no part of a longer Latin word.
fn is_word(text: &str, at: &Range<usize>) -> bool {
    let joins = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() && c < AFTER_LATIN);
    !joins(text[..at.start].chars().next_back()) && !joins(text[at.end..].chars().next())
}

/// The date `text` says: as ISO 8601 writes it, in digits in the person's
/// order, or with the month's name, where one without a year is of this
/// year.
pub(super) fn read_date(
    text: &str,
    names: &Names,
    words: &Translations,
    language: &LanguageIdentifier,
) -> Option<Date> {
    let text = text.trim();
    if text.len() > PASTED_MOST {
        return None;
    }
    if let Ok(date) = Date::from_str(text) {
        return Some(date);
    }
    let glyphs = Glyphs::of(words);
    let mut rest = text.to_lowercase();
    let Some((month, at)) = find_month(&rest, names, language) else {
        return read_digits(&numbers(&rest, &glyphs)?, language);
    };
    // The month's name may have digits of its own, as in Japanese.
    rest.replace_range(at, " ");
    let is_year = |run: (u32, usize)| run.1 > 2 || run.0 > 31;
    let (day, year) = match *numbers(&rest, &glyphs)?.as_slice() {
        [day] => (day, today().year()),
        [first, second] if is_year(first) => (second, year_of(first.0, first.1)?),
        [first, second] => (first, year_of(second.0, second.1)?),
        _ => return None,
    };
    Date::new(year, month, u8::try_from(day.0).ok()?)
}

/// The date of three numbers in the person's order, or of a year, a month
/// and a day where the first can only be a year.
fn read_digits(runs: &[(u32, usize)], language: &LanguageIdentifier) -> Option<Date> {
    if runs.len() != 3 {
        return None;
    }
    let order = match runs {
        [(_, digits), ..] if *digits > 2 => vec![Part::Year, Part::Month, Part::Day],
        _ => digit_order(language),
    };
    let of = |part| order.iter().position(|p| *p == part).and_then(|at| runs.get(at));
    let (year, month, day) = (of(Part::Year)?, of(Part::Month)?, of(Part::Day)?);
    Date::new(year_of(year.0, year.1)?, u8::try_from(month.0).ok()?, u8::try_from(day.0).ok()?)
}

/// The day of this year that two numbers say, in the order in which a range
/// of this year writes them.
fn read_month_day(text: &str, words: &Translations, language: &LanguageIdentifier) -> Option<Date> {
    let runs = numbers(text, &Glyphs::of(words))?;
    let wanted = Wanted::MonthDay(today());
    let written = written_with_parts(language, HourCycle::H23, wanted)?;
    let mut order = written.parts.iter().filter_map(|(_, name)| Part::of(name));
    let ((&[month, day], Part::Month) | (&[day, month], Part::Day)) =
        (runs.as_slice(), order.next()?)
    else {
        return None;
    };
    Date::new(today().year(), u8::try_from(month.0).ok()?, u8::try_from(day.0).ok()?)
}

/// The two days `text` says: as a field of a range writes them, or as
/// ISO 8601 does ("2026-12-14/2026-12-23").
pub(super) fn read_range(
    text: &str,
    names: &Names,
    words: &Translations,
    language: &LanguageIdentifier,
) -> Option<(Date, Date)> {
    let text = without_isolates(text);
    let text = text.trim();
    // Two dates and the words between them.
    if text.len() > 3 * PASTED_MOST {
        return None;
    }
    if let Some((first, last)) = text.split_once('/')
        && let (Ok(first), Ok(last)) = (Date::from_str(first.trim()), Date::from_str(last.trim()))
    {
        return Some((first.min(last), first.max(last)));
    }
    let sentence = without_isolates(&range_sentence(words));
    let (from, to) = (sentence.find(FROM)?, sentence.find(TO)?);
    let (before, after) = (sentence.get(..from.min(to))?, sentence.get(from.max(to) + 1..)?);
    let between = sentence.get(from.min(to) + 1..from.max(to))?;
    let text = text.strip_prefix(before.trim_start()).unwrap_or(text);
    let text = text.strip_suffix(after.trim_end()).unwrap_or(text);
    if between.is_empty() {
        return None;
    }
    let (one, other) = text.split_once(between)?;
    let read = |text| {
        read_date(text, names, words, language).or_else(|| read_month_day(text, words, language))
    };
    let (one, other) = (read(one)?, read(other)?);
    Some((one.min(other), one.max(other)))
}

/// `text` without the marks that keep a translation's direction, which are
/// no part of what a person copies.
pub(super) fn without_isolates(text: &str) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

/// The time `text` says: as ISO 8601 writes it, or as the person's clock
/// does.
pub(super) fn read_time(text: &str, names: &Names, words: &Translations) -> Option<Time> {
    let text = text.trim();
    if text.len() > PASTED_MOST {
        return None;
    }
    if let Ok(time) = Time::from_str(text) {
        return Some(time);
    }
    let glyphs = Glyphs::of(words);
    let plain = |text: &str| -> String {
        text.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect()
    };
    let letters = plain(text);
    let half = (0..2).find(|&half| !letters.is_empty() && plain(&names.periods[half]) == letters);
    if half.is_none() && !letters.is_empty() {
        return None;
    }
    let runs = numbers(text, &glyphs)?;
    let field = |at: usize| runs.get(at).map_or(Some(0), |run| u8::try_from(run.0).ok());
    let (mut hour, minute, second) = (field(0)?, field(1)?, field(2)?);
    if runs.len() < 2 || minute > 59 || second > 59 {
        return None;
    }
    if let Some(half) = half {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + 12 * half as u8;
    }
    (hour < 24).then(|| Time::new(hour, minute).with_second(second))
}

/// The days of `reach` as a pair.
pub(super) fn reach_of(range: &RangeInclusive<Date>) -> (Date, Date) {
    (*range.start(), *range.end())
}
