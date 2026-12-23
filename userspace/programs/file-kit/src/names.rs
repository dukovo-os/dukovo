// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a file's name, its size and its dates are said.
//!
//! A name is somebody else's: it came with a download or on a stick. What
//! could turn it around or hide a part of it is shown as a small box, so
//! that `photo[RLO]gpj.exe` never reads as a picture.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use dukui::format;
use dukui::format::DateStyle;
use dukui::time::{Date, Time};
use dukui::{DateTime, Text, t};
use file_work::plan::Moment;
use icu_properties::props::{DefaultIgnorableCodePoint, GeneralCategory};
use icu_properties::{CodePointMapData, CodePointSetData};

use crate::list::{Item, What};

/// The name of a file in its folder, shared by the row, the order and the
/// selection. In the Trash it is the whole path there.
pub type Name = Arc<str>;

/// What stands for a character that cannot be seen.
const BOX: char = '\u{25a1}';

/// `name` with a small box for each character that turns text around,
/// breaks the line or cannot be seen.
///
/// Two joiners stay between letters that they join, as in Persian words and
/// in the pictures of families: they are how such a name is written.
#[must_use]
pub fn shown(name: &str) -> Cow<'_, str> {
    if name.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
        return Cow::Borrowed(name);
    }
    let letters: Vec<char> = name.chars().collect();
    let odd = |at: usize| is_odd(letters[at]) && !joins(&letters, at);
    if !(0..letters.len()).any(odd) {
        return Cow::Borrowed(name);
    }
    (0..letters.len()).map(|at| if odd(at) { BOX } else { letters[at] }).collect()
}

/// Whether `letter` shows nothing of itself, or changes how what is beside
/// it reads.
fn is_odd(letter: char) -> bool {
    // The braille pattern without a dot is a letter that shows nothing.
    letter == '\u{2800}'
        || matches!(
            CodePointMapData::<GeneralCategory>::new().get(letter),
            GeneralCategory::Control
                | GeneralCategory::Format
                | GeneralCategory::LineSeparator
                | GeneralCategory::ParagraphSeparator
                | GeneralCategory::PrivateUse
                | GeneralCategory::Unassigned
        )
        || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(letter)
}

/// Whether the character `at` is one that other characters there need: a
/// joiner between two that are no ASCII, the form of an emoji after one, or
/// the letters of a flag.
fn joins(letters: &[char], at: usize) -> bool {
    let wide = |at: Option<usize>| {
        at.and_then(|at| letters.get(at)).is_some_and(|letter| !letter.is_ascii())
    };
    match letters[at] {
        '\u{200c}' | '\u{200d}' => wide(at.checked_sub(1)) && wide(Some(at + 1)),
        // "©️" and "1️⃣" have it after a character that is no emoji alone.
        '\u{fe0e}' | '\u{fe0f}' => at
            .checked_sub(1)
            .is_some_and(|before| !is_odd(letters[before]) && letters[before] != ' '),
        '\u{e0020}'..='\u{e007f}' => {
            let start = letters[..at]
                .iter()
                .rposition(|letter| !matches!(letter, '\u{e0020}'..='\u{e007f}'));
            start.is_some_and(|start| letters[start] == '\u{1f3f4}')
        }
        _ => false,
    }
}

/// `name` as a row shows it: without its ending where the person has
/// endings off, and safe to show. A folder's name has no ending, and one
/// that would be all ending stays as it is.
#[must_use]
pub fn in_row(item: &Item, endings: bool) -> Cow<'_, str> {
    if endings || item.what != What::File {
        return shown(&item.name);
    }
    shown(file_work::names::stem_and_ending(&item.name).0)
}

/// How sizes are counted, `units` in files.json(5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    /// 1 KB is 1,000 bytes, as drives are sold.
    #[default]
    Thousand,
    /// 1 KiB is 1,024 bytes.
    Binary,
}

/// A size as a row says it: "48 KB", "8.2 MB", "1.8 GB". A file that is not
/// empty has at least 1 KB.
#[must_use]
pub fn size(bytes: u64, units: Units) -> Text {
    let step: f64 = match units {
        Units::Thousand => 1000.0,
        Units::Binary => 1024.0,
    };
    // A size is said with two digits or three; a float has fifteen.
    let kilo = (bytes as f64 / step).ceil();
    if kilo < step {
        return match units {
            Units::Thousand => t!("file-kit-size-kb", value = kilo),
            Units::Binary => t!("file-kit-size-kib", value = kilo),
        };
    }
    let mut scaled = bytes as f64 / step / step;
    let mut unit = 0;
    // What rounds up to a whole step reads as the next unit.
    while unit < 3 && round(scaled) >= step {
        scaled /= step;
        unit += 1;
    }
    let value = round(scaled);
    match (units, unit) {
        (Units::Thousand, 0) => t!("file-kit-size-mb", value = value),
        (Units::Thousand, 1) => t!("file-kit-size-gb", value = value),
        (Units::Thousand, 2) => t!("file-kit-size-tb", value = value),
        (Units::Thousand, _) => t!("file-kit-size-pb", value = value),
        (Units::Binary, 0) => t!("file-kit-size-mib", value = value),
        (Units::Binary, 1) => t!("file-kit-size-gib", value = value),
        (Units::Binary, 2) => t!("file-kit-size-tib", value = value),
        (Units::Binary, _) => t!("file-kit-size-pib", value = value),
    }
}

/// `value` to one digit after the point below ten, and to none above.
fn round(value: f64) -> f64 {
    let tenths = (value * 10.0).round() / 10.0;
    if tenths < 10.0 { tenths } else { value.round() }
}

/// A size with its bytes: "48 KB (48,213 bytes)".
#[must_use]
pub fn size_and_bytes(bytes: u64, units: Units) -> Text {
    t!("file-kit-size-and-bytes", size = size(bytes, units), bytes = bytes)
}

/// The instant of a file's time.
#[must_use]
pub fn instant(moment: Moment) -> DateTime {
    let Moment(seconds, nanoseconds) = moment;
    let epoch = SystemTime::UNIX_EPOCH;
    let whole = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 { epoch.checked_sub(whole) } else { epoch.checked_add(whole) };
    let time = time.and_then(|time| time.checked_add(Duration::from_nanos(nanoseconds.into())));
    // No clock of Dukovo gives a time that far out: a drive's garbage.
    DateTime::from(time.unwrap_or(epoch))
}

/// The moment of `instant` as a file's time.
pub(crate) fn moment(instant: DateTime) -> Moment {
    let time = SystemTime::from(instant);
    let seconds = |time: Duration| i64::try_from(time.as_secs()).unwrap_or(i64::MAX);
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => Moment(seconds(after), after.subsec_nanos()),
        Err(before) => Moment(-seconds(before.duration()), 0),
    }
}

/// When something was, as a row says it: "Today, 4:12 PM", "Yesterday, 9:14
/// PM", "December 2", and "December 2, 2025" for another year. The words
/// hold until [`next_day`].
#[must_use]
pub fn when(at: DateTime, now: DateTime) -> Text {
    match at.date().days_until(now.date()) {
        0 => t!("file-kit-when-today", time = format::time(at.time())),
        1 => t!("file-kit-when-yesterday", time = format::time(at.time())),
        _ => day(at.date(), now.date()),
    }
}

/// A day beside today: "Today", "Yesterday", "December 2", "December 2,
/// 2025".
#[must_use]
pub fn day(day: Date, today: Date) -> Text {
    match day.days_until(today) {
        0 => t!("file-kit-today"),
        1 => t!("file-kit-yesterday"),
        _ if day.year() == today.year() => format::month_day(day),
        _ => format::date(day, DateStyle::Long),
    }
}

/// When something was, with everything: "January 4, 2026, 10:20 AM".
#[must_use]
pub fn when_in_full(at: DateTime) -> Text {
    t!(
        "file-kit-when-in-full",
        date = format::date(at.date(), DateStyle::Long),
        time = format::time(at.time())
    )
}

/// When the next day begins where the person is, and "Today" is no longer
/// true: a window that shows dates builds its rows again then
/// ([`dukui::at`]).
#[must_use]
pub fn next_day(now: DateTime) -> DateTime {
    now.date().plus_days(1).at(Time::new(0, 0))
}

/// A row as a screen reader says it: "budget.ods, Spreadsheet, 48 KB,
/// changed yesterday, 9:14 PM", and what is special about it. Where it stands
/// in the list and whether it is chosen, the list says.
#[must_use]
pub fn read_out(item: &Item, now: DateTime, units: Units) -> Text {
    let mut parts = vec![item.kind.words()];
    parts.extend(item.size().map(|bytes| size(bytes, units)));
    if let Some(facts) = &item.facts {
        parts.push(t!("file-kit-read-changed", when = when(instant(facts.modified), now)));
    }
    parts.extend(crate::marks::of(item).map(crate::marks::Mark::words));
    joined(Text::from(shown(&item.name).into_owned()), parts)
}

/// `first` and the `rest` with commas between, in the person's language.
fn joined(first: Text, rest: Vec<Text>) -> Text {
    rest.into_iter()
        .fold(first, |before, next| t!("file-kit-read-and", before = before, next = next))
}
