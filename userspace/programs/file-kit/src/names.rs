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

use crate::kinds;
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
/// that would be all ending stays as it is. So does one that would still
/// have an ending: `invoice.pdf.sh` is a script, and no PDF.
#[must_use]
pub fn in_row(item: &Item, endings: bool) -> Cow<'_, str> {
    if item.what == What::File { of_file(&item.name, endings) } else { shown(&item.name) }
}

/// The name `name` of a file in the same way.
#[must_use]
pub fn of_file(name: &str, endings: bool) -> Cow<'_, str> {
    if endings {
        return shown(name);
    }
    let (stem, _) = file_work::names::stem_and_ending(name);
    shown(if kinds::is_told_by(stem) { name } else { stem })
}

/// What a new folder is called at first.
#[must_use]
pub fn new_folder() -> Text {
    t!("file-kit-name-new-folder")
}

/// What a link to the file `name` is called, for one that is made beside
/// it. The marks that keep a part of a sentence apart, U+2068 and U+2069,
/// do not belong into the name on the disk.
#[must_use]
pub fn link_to(name: &str) -> Text {
    t!("file-kit-name-link", name = name.to_owned())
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

/// When something was, as a row says it: "Today, 16:12", "Yesterday, 9:14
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
        _ => day_alone(day, today),
    }
}

/// A day within a year that is still to come, which needs no year to be
/// known: "Today" or "January 22".
#[must_use]
pub fn coming(day: Date, today: Date) -> Text {
    if day == today { t!("file-kit-today") } else { format::long_month_day(day) }
}

/// Since when something is, within a sentence: "9:38 PM" for today, else
/// the day.
#[must_use]
pub fn since(at: DateTime, now: DateTime) -> Text {
    if at.date() == now.date() { format::time(at.time()) } else { day_alone(at.date(), now.date()) }
}

/// "December 2", or "December 2, 2025" for another year.
pub(crate) fn day_alone(day: Date, today: Date) -> Text {
    if day.year() == today.year() {
        format::long_month_day(day)
    } else {
        format::date(day, DateStyle::Long)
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
/// in the list and whether it is chosen, the list says. `is_served` says
/// whether it is shared on the network.
#[must_use]
pub fn read_out(item: &Item, is_served: bool, now: DateTime, units: Units) -> Text {
    let mut parts = vec![item.kind.words()];
    parts.extend(item.size().map(|bytes| size(bytes, units)));
    if let Some(facts) = &item.facts {
        parts.push(t!("file-kit-read-changed", when = when(instant(facts.modified), now)));
    }
    parts.extend(crate::marks::of(item, is_served).map(crate::marks::Mark::words));
    joined(Text::from(shown(&item.name).into_owned()), parts)
}

/// `first` and the `rest` with commas between, in the person's language.
fn joined(first: Text, rest: Vec<Text>) -> Text {
    rest.into_iter()
        .fold(first, |before, next| t!("file-kit-read-and", before = before, next = next))
}

#[cfg(test)]
mod tests {
    use dukui::time::Date;

    use super::*;
    use crate::list::{Access, May};
    use crate::scratch::{facts, item, said};

    #[test]
    fn a_name_shows_every_character_that_would_deceive() {
        // Turned around, this reads as a picture.
        assert_eq!(shown("photo\u{202e}gpj.exe"), "photo□gpj.exe");
        assert_eq!(shown("two\nlines\tand a tab"), "two□lines□and a tab");
        assert_eq!(shown("in\u{200b}visible\u{2800}"), "in□visible□");
        assert_eq!(shown("a\u{200d}b"), "a□b", "there is nothing to join");
        assert_eq!(shown("\u{feff}a\u{fe0f}"), "□a\u{fe0f}");
        assert_eq!(shown("\u{e0061}"), "□", "a letter of a flag without the flag");
    }

    #[test]
    fn names_in_every_script_stay_as_they_are() {
        for name in [
            "plain name (1).txt",
            "Müller – Straße.odt",
            "夏の写真.jpg",
            "ملف عربي.txt",
            // Persian, with a joiner that keeps two letters apart.
            "می\u{200c}خواهم.txt",
            "क्\u{200d}ष.txt",
            // A family, a keycap and the flag of Scotland.
            "👨\u{200d}👩\u{200d}👧 1\u{fe0f}\u{20e3}.png",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
        ] {
            assert!(matches!(shown(name), Cow::Borrowed(same) if same == name), "{name}");
        }
    }

    #[test]
    fn an_ending_is_left_off_only_a_file_that_has_a_name_beside_it() {
        let file = |name| item(name, What::File);
        assert_eq!(in_row(&file("letter.odt"), false), "letter");
        assert_eq!(in_row(&file("letter.odt"), true), "letter.odt");
        assert_eq!(in_row(&file(".profile"), false), ".profile");
        assert_eq!(in_row(&item("work.old", What::Folder), false), "work.old");
        assert_eq!(in_row(&file("site.tar.gz"), false), "site");
        assert_eq!(in_row(&file("report.2026.odt"), false), "report.2026");
        assert_eq!(in_row(&file("invoice.pdf.sh"), false), "invoice.pdf.sh", "it is no PDF");
        assert_eq!(in_row(&file("photo.JPG.exe"), false), "photo.JPG.exe");
    }

    #[test]
    fn a_size_has_two_or_three_digits() {
        let thousand = |bytes| said(&size(bytes, Units::Thousand));
        for (bytes, words) in [
            (0, "0 KB"),
            (1, "1 KB"),
            (48_213, "49 KB"),
            (999_000, "999 KB"),
            (999_001, "1 MB"),
            (8_200_000, "8.2 MB"),
            (9_960_000, "10 MB"),
            (999_600_000, "1 GB"),
            (1_800_000_000, "1.8 GB"),
            (4_000_000_000_000, "4 TB"),
            (u64::MAX, "18,447 PB"),
        ] {
            assert_eq!(thousand(bytes), words, "{bytes}");
        }
        assert_eq!(said(&size(1024 * 1024, Units::Binary)), "1 MiB");
        assert_eq!(said(&size(1023, Units::Binary)), "1 KiB");
        assert_eq!(said(&size_and_bytes(48_213, Units::Thousand)), "49 KB (48,213 bytes)");
    }

    #[test]
    fn a_date_is_said_from_today() {
        let at = |day: &str, hour| day.parse::<Date>().unwrap().at(Time::new(hour, 12));
        let now = at("2026-12-23", 18);
        let when = |day, hour| said(&when(at(day, hour), now));
        assert_eq!(when("2026-12-23", 16), "Today, 16:12");
        assert_eq!(when("2026-12-22", 9), "Yesterday, 09:12");
        assert_eq!(when("2026-12-02", 9), "December 2");
        assert_eq!(when("2025-12-02", 9), "December 2, 2025");
        assert_eq!(when("2026-12-24", 9), "December 24", "a clock was wrong");
        let comes = |day: &str| said(&coming(day.parse().unwrap(), now.date()));
        assert_eq!(
            (comes("2026-12-23"), comes("2027-01-22")),
            ("Today".into(), "January 22".into())
        );
        assert_eq!(next_day(now), "2026-12-24".parse::<Date>().unwrap().at(Time::new(0, 0)));
        assert_eq!(instant(moment(now)), now);
        let before = Moment(-5, 0);
        assert_eq!(moment(instant(before)), before, "before 1970");
    }

    #[test]
    fn a_reader_hears_the_row_with_its_marks() {
        let at = "2026-12-23".parse::<Date>().unwrap().at(Time::new(12, 0));
        let mut facts = facts(48_000, moment(at).0);
        let may = May { open: true, change: false };
        facts.access = Some(Access { may, ..Access::default() });
        let row = item("budget.ods", What::File).with_facts(facts);
        let words = said(&read_out(&row, false, at, Units::Thousand));
        assert!(words.starts_with("budget.ods, "), "{words}");
        assert!(words.contains(", 48 KB, changed Today, 12:00"), "{words}");
        assert!(words.ends_with("You may not change it"), "{words}");
    }
}
