// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas and the desktop say of a file beside what every app does: its
//! name without its ending, its size with the bytes, a whole row for the
//! screen reader. The names, sizes and dates themselves are DukUI's
//! `format::file_name`, `file_size` and `when`.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use dukui::format;
use dukui::format::DateStyle;
use dukui::time::{Date, Time};
use dukui::{DateTime, Text, t};
use file_work::plan::Moment;

use crate::kinds;
use crate::list::{Item, What};

/// The name of a file in its folder, shared by the row, the order and the
/// selection. In the Trash it is the whole path there.
pub type Name = Arc<str>;

/// `name` as a row shows it: without its ending where the person has
/// endings off, and safe to show. A folder's name has no ending, and one
/// that would be all ending stays as it is. So does one that would still
/// have an ending: `invoice.pdf.sh` is a script, and no PDF.
#[must_use]
pub fn in_row(item: &Item, endings: bool) -> Cow<'_, str> {
    if item.what == What::File {
        of_file(&item.name, endings)
    } else {
        format::file_name(&item.name)
    }
}

/// The name `name` of a file in the same way.
#[must_use]
pub fn of_file(name: &str, endings: bool) -> Cow<'_, str> {
    if endings {
        return format::file_name(name);
    }
    let (stem, _) = file_work::names::stem_and_ending(name);
    format::file_name(if kinds::is_told_by(stem) { name } else { stem })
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

/// A size with its bytes: "48 KB (48,213 bytes)".
#[must_use]
pub fn size_and_bytes(bytes: u64) -> Text {
    t!("file-kit-size-and-bytes", size = format::file_size(bytes), bytes = bytes)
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

/// A day within a year that is still to come, which needs no year to be
/// known: "Today" or "January 22".
#[must_use]
pub fn coming(day: Date, today: Date) -> Text {
    if day == today { format::day(day, today) } else { format::long_month_day(day) }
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
pub fn read_out(item: &Item, is_served: bool, now: DateTime) -> Text {
    let mut parts = vec![item.kind.words()];
    parts.extend(item.size().map(format::file_size));
    if let Some(facts) = &item.facts {
        parts.push(t!("file-kit-read-changed", when = format::when(instant(facts.modified), now)));
    }
    parts.extend(crate::marks::of(item, is_served).map(crate::marks::Mark::words));
    joined(Text::from(format::file_name(&item.name).into_owned()), parts)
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
    fn a_day_within_a_sentence_is_said_from_today() {
        let at = |day: &str, hour| day.parse::<Date>().unwrap().at(Time::new(hour, 12));
        let now = at("2026-12-23", 18);
        let since = |day, hour| said(&since(at(day, hour), now));
        assert_eq!(since("2026-12-23", 16), "16:12");
        assert_eq!(since("2026-12-22", 9), "December 22");
        assert_eq!(since("2025-12-02", 9), "December 2, 2025");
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
    fn a_size_stands_beside_its_bytes() {
        assert_eq!(said(&size_and_bytes(48_213)), "49 KB (48,213 bytes)");
    }

    #[test]
    fn a_reader_hears_the_row_with_its_marks() {
        let at = "2026-12-23".parse::<Date>().unwrap().at(Time::new(12, 0));
        let mut facts = facts(48_000, moment(at).0);
        let may = May { open: true, change: false };
        facts.access = Some(Access { may, ..Access::default() });
        let row = item("budget.ods", What::File).with_facts(facts);
        let words = said(&read_out(&row, false, at));
        assert!(words.starts_with("budget.ods, "), "{words}");
        assert!(words.contains(", 48 KB, changed Today, 12:00"), "{words}");
        assert!(words.ends_with("You may not change it"), "{words}");
    }
}
