// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a file's name, its size and its date are said (`format::file_name`,
//! `file_size`, `when` and `day`), alike in every app: in a title, a tab, a
//! list and a question.
//!
//! A name is somebody else's: it came with a download or on a stick. What
//! could turn it around or hide a part of it is shown as a small box, so
//! that `photo[RLO]gpj.exe` never reads as a picture.

use std::borrow::Cow;

use icu_properties::props::{
    DefaultIgnorableCodePoint, Emoji, GeneralCategory, UnifiedIdeograph,
};
use icu_properties::{CodePointMapData, CodePointSetData};

use super::number::size_of;
use super::{DateStyle, date, long_month_day, time};
use crate::Text;
use crate::time::settings::time_settings;
use crate::time::{Date, DateTime};

/// What stands for a character that cannot be seen.
const BOX: char = '\u{25a1}';

/// Shows `name`, which anybody may have given, with a small box for each
/// character that turns text around, breaks the line or cannot be seen. Use
/// it wherever a file's name is read: in a title, a tab, a row, a question.
/// What is done with the file takes the name as it is.
///
/// Two joiners stay between letters that they join, as in Persian words and
/// in the pictures of families: they are how such a name is written.
#[must_use]
pub fn file_name(name: &str) -> Cow<'_, str> {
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
/// joiner between two that are no ASCII, the form of an emoji or of a Chinese
/// character after one, or the letters of a flag.
fn joins(letters: &[char], at: usize) -> bool {
    let wide = |at: Option<usize>| {
        at.and_then(|at| letters.get(at)).is_some_and(|letter| !letter.is_ascii())
    };
    let before = at.checked_sub(1).map(|before| letters[before]);
    match letters[at] {
        '\u{200c}' | '\u{200d}' => wide(at.checked_sub(1)) && wide(Some(at + 1)),
        // After a letter it would show nothing, and one name could stand for
        // two files. A digit counts as an emoji for the sake of "1️⃣".
        '\u{fe0e}' | '\u{fe0f}' => before.is_some_and(|before| {
            let is_key = letters.get(at + 1) == Some(&'\u{20e3}');
            CodePointSetData::new::<Emoji>().contains(before) && (!before.is_ascii() || is_key)
        }),
        // Names of people and places in Japan are written with them.
        '\u{e0100}'..='\u{e01ef}' => before
            .is_some_and(|before| CodePointSetData::new::<UnifiedIdeograph>().contains(before)),
        '\u{e0020}'..='\u{e007f}' => {
            let start = letters[..at]
                .iter()
                .rposition(|letter| !matches!(letter, '\u{e0020}'..='\u{e007f}'));
            start.is_some_and(|start| letters[start] == '\u{1f3f4}')
        }
        _ => false,
    }
}

/// Writes a file's size in two digits or three, as a row says it: "48 KB",
/// "8.2 MB", "1.8 GB", or "46 KiB" for a person who chose to count in 1,024s.
/// A file that is not empty has at least 1 KB. For an amount of data in
/// general, down to its bytes, there is [`bytes`](super::bytes).
#[must_use]
pub fn file_size(bytes: u64) -> Text {
    let step = time_settings().size_step();
    // A size is said with two digits or three; a float has fifteen.
    let kilo = (bytes as f64 / step).ceil();
    if kilo < step {
        return size_of(kilo, 1);
    }
    let mut scaled = bytes as f64 / step / step;
    let mut unit = 2;
    // What rounds up to a whole step reads as the next unit.
    while unit < 5 && round(scaled) >= step {
        scaled /= step;
        unit += 1;
    }
    size_of(round(scaled), unit)
}

/// `value` to one digit after the point below ten, and to none above.
fn round(value: f64) -> f64 {
    let tenths = (value * 10.0).round() / 10.0;
    if tenths < 10.0 { tenths } else { value.round() }
}

/// Writes when something was, as a row says it: "Today, 16:12", "Yesterday,
/// 9:14 PM", "December 2", and "December 2, 2025" for another year than that
/// of `now`. Its words hold until the next midnight. For a distance such as
/// "3 minutes ago" there is [`relative`](super::relative).
#[must_use]
pub fn when(at: DateTime, now: DateTime) -> Text {
    match at.date().days_until(now.date()) {
        0 => Text::message("dukui-format-when-today").arg("time", time(at.time())),
        1 => Text::message("dukui-format-when-yesterday").arg("time", time(at.time())),
        _ => day(at.date(), now.date()),
    }
}

/// Writes a day beside `today`: "Today", "Yesterday", "December 2", and
/// "December 2, 2025" for another year.
#[must_use]
pub fn day(day: Date, today: Date) -> Text {
    match day.days_until(today) {
        0 => Text::message("dukui-format-today"),
        1 => Text::message("dukui-format-yesterday"),
        _ if day.year() == today.year() => long_month_day(day),
        _ => date(day, DateStyle::Long),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Time;
    use crate::time::settings::set_binary_sizes_for_test;

    fn said(text: &Text) -> String {
        text.in_english().replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn a_name_shows_every_character_that_would_deceive() {
        // Turned around, this reads as a picture.
        assert_eq!(file_name("photo\u{202e}gpj.exe"), "photo□gpj.exe");
        assert_eq!(file_name("two\nlines\tand a tab"), "two□lines□and a tab");
        assert_eq!(file_name("in\u{200b}visible\u{2800}"), "in□visible□");
        assert_eq!(file_name("a\u{200d}b"), "a□b", "there is nothing to join");
        assert_eq!(file_name("\u{feff}a\u{fe0f}"), "□a□");
        assert_eq!(file_name("1\u{fe0f}.txt é\u{e0100}"), "1□.txt é□");
        assert_eq!(file_name("\u{e0061}"), "□", "a letter of a flag without the flag");
    }

    #[test]
    fn names_in_every_script_stay_as_they_are() {
        for name in [
            "plain name (1).txt",
            "Müller – Straße.odt",
            "夏の写真.jpg",
            // The town of Katsuragi, with the form of its first letter.
            "葛\u{e0100}城市.txt",
            "❤\u{fe0f} ©\u{fe0f}.txt",
            "ملف عربي.txt",
            // Persian, with a joiner that keeps two letters apart.
            "می\u{200c}خواهم.txt",
            "क्\u{200d}ष.txt",
            // A family, a keycap and the flag of Scotland.
            "👨\u{200d}👩\u{200d}👧 1\u{fe0f}\u{20e3}.png",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
        ] {
            assert!(matches!(file_name(name), Cow::Borrowed(same) if same == name), "{name}");
        }
    }

    #[test]
    fn a_size_has_two_or_three_digits() {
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
            assert_eq!(said(&file_size(bytes)), words, "{bytes}");
        }
        set_binary_sizes_for_test(true);
        assert_eq!(said(&file_size(1024 * 1024)), "1 MiB");
        assert_eq!(said(&file_size(1023)), "1 KiB");
        assert_eq!(said(&crate::format::bytes(1536)), "1.5 KiB");
        assert_eq!(said(&crate::format::bytes(1000)), "1,000 bytes");
        set_binary_sizes_for_test(false);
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
        let day = |of: &str| said(&day(of.parse().unwrap(), now.date()));
        assert_eq!([day("2026-12-23"), day("2026-12-22")], ["Today", "Yesterday"]);
    }
}
