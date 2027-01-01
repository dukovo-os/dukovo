// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Durations in English and in Arabic, a language that reads right to left
//! and has six plural forms.

use std::time::Duration;

use super::{DurationStyle, duration};
use crate::Text;
use crate::i18n::{Catalog, Translations};
use crate::window_tree::env::Direction;

const ARABIC: &str = "\
dukui-duration-hours = { $count ->
    [one] ساعة
    [two] ساعتان
    [few] { $count } ساعات
   *[other] { $count } ساعة
}
dukui-duration-minutes = { $count ->
    [one] دقيقة
    [two] دقيقتان
    [few] { $count } دقائق
   *[other] { $count } دقيقة
}
dukui-duration-seconds = { $count ->
    [one] ثانية
    [two] ثانيتان
    [few] { $count } ثوانٍ
   *[other] { $count } ثانية
}
dukui-duration-join = { $first } و{ $second }
";

/// `text` in English without the marks that isolate its arguments.
fn english(text: &Text) -> String {
    text.in_english().replace(['\u{2068}', '\u{2069}'], "")
}

fn arabic(text: &Text) -> String {
    let mut catalog = Catalog::new();
    catalog.add("ar", ARABIC);
    let translations = Translations::new(&["ar"], &catalog);
    assert_eq!(translations.direction(), Direction::RightToLeft);
    translations.format(text).replace(['\u{2068}', '\u{2069}'], "")
}

fn clock(seconds: u64) -> String {
    english(&duration(Duration::from_secs(seconds), DurationStyle::Clock))
}

fn spoken(seconds: u64) -> String {
    english(&duration(Duration::from_secs(seconds), DurationStyle::Spoken))
}

#[test]
fn a_clock_counts_minutes_and_two_digit_seconds() {
    assert_eq!(clock(134), "2:14");
    assert_eq!(clock(5), "0:05");
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(59 * 60 + 59), "59:59");
}

#[test]
fn a_clock_shows_hours_from_the_first_hour_on() {
    assert_eq!(clock(3600), "1:00:00");
    assert_eq!(clock(3600 + 2 * 60 + 3), "1:02:03");
    assert_eq!(clock(30 * 3600 + 61), "30:01:01");
}

#[test]
fn a_clock_drops_the_fraction_of_a_second() {
    let shown = duration(Duration::from_millis(134_999), DurationStyle::Clock);
    assert_eq!(english(&shown), "2:14");
}

#[test]
fn words_name_each_part_and_agree_with_its_count() {
    assert_eq!(spoken(134), "2 minutes 14 seconds");
    assert_eq!(spoken(61), "1 minute 1 second");
    assert_eq!(spoken(3600), "1 hour");
    assert_eq!(spoken(3600 + 2 * 60 + 3), "1 hour 2 minutes 3 seconds");
    assert_eq!(spoken(2 * 3600 + 5), "2 hours 5 seconds");
}

#[test]
fn a_length_under_a_second_is_said_as_zero_seconds() {
    assert_eq!(spoken(0), "0 seconds");
    let shown = duration(Duration::from_millis(900), DurationStyle::Spoken);
    assert_eq!(english(&shown), "0 seconds");
}

#[test]
fn the_longest_duration_has_a_clock() {
    let shown = duration(Duration::MAX, DurationStyle::Clock);
    assert!(english(&shown).starts_with("5124095576030431:"));
}

#[test]
fn arabic_has_its_own_plural_forms_and_joins_the_parts_its_own_way() {
    let words = |seconds| duration(Duration::from_secs(seconds), DurationStyle::Spoken);
    assert_eq!(arabic(&words(134)), "دقيقتان و14 ثانية");
    assert_eq!(arabic(&words(61)), "دقيقة وثانية");
    assert_eq!(arabic(&words(3 * 3600 + 5)), "3 ساعات و5 ثوانٍ");
    assert_eq!(arabic(&words(2 * 3600 + 2 * 60 + 2)), "ساعتان ودقيقتان وثانيتان");
}

#[test]
fn a_clock_reads_the_same_in_a_language_that_does_not_translate_it() {
    let shown = duration(Duration::from_secs(134), DurationStyle::Clock);
    assert_eq!(arabic(&shown), "2:14");
}

#[test]
fn a_clock_is_one_piece_from_the_left_in_a_text_from_the_right() {
    for seconds in [251, 3600 + 251] {
        let shown = duration(Duration::from_secs(seconds), DurationStyle::Clock).in_english();
        let mut depth = 0;
        for (at, letter) in shown.char_indices() {
            match letter {
                '\u{2068}' => depth += 1,
                '\u{2069}' => depth -= 1,
                _ => assert!(depth > 0, "{shown:?} has {letter:?} at {at} outside the marks"),
            }
        }
        assert_eq!(depth, 0, "{shown:?}");
    }
}

#[test]
fn a_translation_may_change_the_clock_s_separator() {
    let mut catalog = Catalog::new();
    catalog.add("fi", "dukui-duration-clock-minutes = { $minutes }.{ $seconds }\n");
    let translations = Translations::new(&["fi"], &catalog);
    let shown = duration(Duration::from_secs(134), DurationStyle::Clock);
    assert_eq!(translations.format(&shown).replace(['\u{2068}', '\u{2069}'], ""), "2.14");
}

/// `text` as a person who reads `language` sees the English messages.
fn english_for(language: &str, text: &Text) -> String {
    Translations::new(&[language], &Catalog::new())
        .format(text)
        .replace(['\u{2068}', '\u{2069}'], "")
}

#[test]
fn english_words_take_englishs_plural_forms_for_a_person_who_reads_russian() {
    // Russian's "one" is 21, 31, ...: English has "one" only for 1.
    let minutes = duration(Duration::from_mins(21), DurationStyle::Spoken);
    assert_eq!(english_for("ru", &minutes), "21 minutes");
    assert_eq!(english_for("ru", &super::bytes(1)), "1 byte");
    assert_eq!(english_for("ru", &super::bytes(21)), "21 bytes");
}

#[test]
fn english_words_take_englishs_plural_forms_for_a_person_who_reads_french() {
    // French counts 0 and 1 as "one": English counts only 1.
    assert_eq!(english_for("fr", &super::bytes(0)), "0 bytes");
    let seconds = duration(Duration::from_secs(0), DurationStyle::Spoken);
    assert_eq!(english_for("fr", &seconds), "0 seconds");
}

#[test]
fn numbers_in_english_words_are_still_written_the_way_the_person_writes_them() {
    assert_eq!(english_for("de", &super::bytes(21)), "21 bytes");
    assert_eq!(english_for("de", &super::number(1234.5)), "1.234,5");
}

#[test]
fn a_clock_writes_every_part_in_the_digits_of_the_persons_formats() {
    let shown = |seconds: u64| {
        english_for("ar-EG", &duration(Duration::from_secs(seconds), DurationStyle::Clock))
    };
    assert_eq!(shown(5), "٠:٠٥");
    assert_eq!(shown(134), "٢:١٤");
    assert_eq!(shown(3600 + 2 * 60 + 3), "١:٠٢:٠٣");
}
