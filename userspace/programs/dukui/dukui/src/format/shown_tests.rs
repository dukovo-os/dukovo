// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Numbers, sizes, dates, times, lists, relative times and names in
//! English, German, French, Egyptian Arabic, Indian Hindi and Japanese, with
//! the numbers CLDR gives them; Fluent's `NUMBER` and `DATETIME`; and the
//! locale a person chose the formats of.

use std::time::Duration;

use super::{
    DateStyle, NameStyle, PersonName, Width, bytes, date, full_month_day, in_words, list,
    long_month_day, month, month_day, month_year, number, percent, person_name, relative, time,
    time_with_seconds, weekday,
};
use crate::Text;
use crate::i18n::{self, Catalog, Translations};
use crate::time::settings::set_hour_cycle_for_test;
use crate::time::{Date, DateTime, HourCycle, Time, Weekday};

/// `text` as the person who asked for `tag` reads it, without the marks
/// that isolate its arguments.
fn shown(tag: &str, text: &Text) -> String {
    let translations = Translations::new(&[tag], &Catalog::new());
    translations.format(text).replace(['\u{2068}', '\u{2069}'], "")
}

fn day() -> Date {
    Date::new(2026, 12, 9).expect("a day of the calendar")
}

/// The same `text` in each of the six languages, in the order the tests
/// list their expectations.
const LANGUAGES: [&str; 6] = ["en-US", "de-DE", "fr-FR", "ar-EG", "hi-IN", "ja-JP"];

fn in_each(text: &Text) -> Vec<String> {
    LANGUAGES.iter().map(|tag| shown(tag, text)).collect()
}

#[test]
fn a_number_has_the_digits_separators_and_grouping_of_the_language() {
    assert_eq!(
        in_each(&number(1_234_567.891)),
        [
            "1,234,567.891",
            "1.234.567,891",
            "1\u{202f}234\u{202f}567,891",
            "١٬٢٣٤٬٥٦٧٫٨٩١",
            "12,34,567.891",
            "1,234,567.891",
        ]
    );
}

#[test]
fn a_whole_number_shows_no_fraction() {
    assert_eq!(
        in_each(&number(1234)),
        ["1,234", "1.234", "1\u{202f}234", "١٬٢٣٤", "1,234", "1,234"]
    );
    assert_eq!(shown("en-US", &number(-5)), "-5");
    assert_eq!(shown("en-US", &number(0)), "0");
}

#[test]
fn a_number_rounds_to_three_fraction_digits_half_away_from_zero() {
    assert_eq!(shown("en-US", &number(0.12349)), "0.123");
    assert_eq!(shown("en-US", &number(0.1235)), "0.124");
    assert_eq!(shown("en-US", &number(-0.1235)), "-0.124");
    assert_eq!(shown("en-US", &number(2.0)), "2");
    assert_eq!(shown("en-US", &number(1.5f32)), "1.5");
}

#[test]
fn a_percentage_has_its_sign_where_the_language_puts_it() {
    assert_eq!(
        in_each(&percent(0.256)),
        ["26%", "26\u{a0}%", "26\u{202f}%", "٢٦٪\u{61c}", "26%", "26%"]
    );
    assert_eq!(shown("tr-TR", &percent(0.256)), "%26");
    assert_eq!(shown("fa-IR", &percent(0.256)), "۲۶٪");
    assert_eq!(shown("de-CH", &percent(0.256)), "26%");
    assert_eq!(shown("en-US", &percent(1.0)), "100%");
    assert_eq!(shown("en-US", &percent(0.0)), "0%");
}

#[test]
fn a_size_takes_the_largest_unit_that_keeps_it_above_one() {
    let shown = |count| shown("en-US", &bytes(count));
    assert_eq!(shown(0), "0 bytes");
    assert_eq!(shown(1), "1 byte");
    assert_eq!(shown(999), "999 bytes");
    assert_eq!(shown(1000), "1 KB");
    assert_eq!(shown(1500), "1.5 KB");
    assert_eq!(shown(1_500_000), "1.5 MB");
    assert_eq!(shown(12_300_000_000), "12.3 GB");
    assert_eq!(shown(2_000_000_000_000), "2 TB");
    assert_eq!(shown(3_400_000_000_000_000), "3.4 PB");
    assert_eq!(shown(u64::MAX), "18,446.7 PB");
}

#[test]
fn a_size_just_below_the_next_unit_rounds_up_into_it() {
    assert_eq!(shown("en-US", &bytes(999_949)), "999.9 KB");
    assert_eq!(shown("en-US", &bytes(999_950)), "1 MB");
}

#[test]
fn a_size_is_written_in_the_languages_digits() {
    assert_eq!(
        in_each(&bytes(1_500_000)),
        ["1.5 MB", "1,5 MB", "1,5 MB", "١٫٥ MB", "1.5 MB", "1.5 MB"]
    );
}

#[test]
fn a_date_is_written_in_each_style_as_the_language_writes_it() {
    let each = |style| in_each(&date(day(), style));
    assert_eq!(
        each(DateStyle::Short),
        ["12/9/26", "09.12.26", "09/12/2026", "٩\u{200f}/١٢\u{200f}/٢٠٢٦", "9/12/26", "2026/12/09"]
    );
    assert_eq!(
        each(DateStyle::Digits),
        [
            "12/9/2026",
            "09.12.2026",
            "09/12/2026",
            "٩\u{200f}/١٢\u{200f}/٢٠٢٦",
            "9/12/2026",
            "2026/12/09"
        ]
    );
    assert_eq!(
        each(DateStyle::Medium),
        [
            "Dec 9, 2026",
            "09.12.2026",
            "9 déc. 2026",
            "٠٩\u{200f}/١٢\u{200f}/٢٠٢٦",
            "9 दिस॰ 2026",
            "2026/12/09"
        ]
    );
    assert_eq!(
        each(DateStyle::Long),
        [
            "December 9, 2026",
            "9. Dezember 2026",
            "9 décembre 2026",
            "٩ ديسمبر ٢٠٢٦",
            "9 दिस\u{902}बर, 2026",
            "2026年12月9日"
        ]
    );
    assert_eq!(
        each(DateStyle::Full),
        [
            "Wednesday, December 9, 2026",
            "Mittwoch, 9. Dezember 2026",
            "mercredi 9 décembre 2026",
            "الأربعاء، ٩ ديسمبر ٢٠٢٦",
            "ब\u{941}धवार, 9 दिस\u{902}बर, 2026",
            "2026年12月9日水曜日"
        ]
    );
}

#[test]
fn a_date_is_shown_in_the_calendar_of_the_language() {
    assert_eq!(shown("th-TH", &date(day(), DateStyle::Short)), "9/12/2569");
    assert_eq!(shown("fa-IR", &date(day(), DateStyle::Short)), "۱۴۰۵/۹/۱۸");
}

/// Has the person's formats be those of `formats`, a tag with its
/// extensions.
fn told(formats: &str) {
    let units = dukui_platform::Look::default();
    crate::time::settings::report(formats, units.measurement, units.temperature);
}

#[test]
fn a_date_in_digits_is_in_the_order_the_person_chose() {
    let short = date(day(), DateStyle::Short);
    told("en-US-x-dmy");
    assert_eq!(
        in_each(&short),
        ["9/12/26", "09.12.26", "09/12/2026", "٩\u{200f}/١٢\u{200f}/٢٠٢٦", "9/12/26", "09/12/2026"]
    );
    told("en-US-x-mdy");
    assert_eq!(
        in_each(&short),
        ["12/9/26", "12.09.26", "12/09/2026", "١٢\u{200f}/٩\u{200f}/٢٠٢٦", "12/9/26", "12/09/2026"]
    );
    // As ISO 8601 has it, in the numerals and the calendar of the
    // language; Japanese has the year first by itself.
    told("en-US-x-ymd");
    assert_eq!(
        in_each(&short),
        ["2026-12-09", "2026-12-09", "2026-12-09", "٢٠٢٦-١٢-٠٩", "2026-12-09", "2026/12/09"]
    );
    assert_eq!(shown("th-TH", &short), "2569-12-09");
}

#[test]
fn a_date_with_words_in_it_is_as_the_language_has_it_whatever_the_order() {
    told("en-US-x-dmy");
    assert_eq!(shown("en-US", &date(day(), DateStyle::Medium)), "Dec 9, 2026");
    assert_eq!(shown("en-US", &date(day(), DateStyle::Full)), "Wednesday, December 9, 2026");
    assert_eq!(shown("ja-JP", &date(day(), DateStyle::Long)), "2026年12月9日");
    assert_eq!(shown("en-US", &month_year(day())), "December 2026");
    assert_eq!(shown("en-US", &long_month_day(day())), "December 9");
    assert_eq!(shown("en-US", &time(Time::new(15, 30))), "15:30");
}

#[test]
fn a_date_with_a_time_after_it_is_reordered_and_the_time_stays() {
    let when = Text::message_in(
        "w",
        "w = { DATETIME($when, dateStyle: \"short\", timeStyle: \"short\", timeZone: \"UTC\") }\n",
    )
    .arg("when", 1_796_817_000_000_i64);
    let of = |formats| {
        told(formats);
        shown("en-US", &when)
    };
    assert_eq!(of("en-US-u-hc-h12"), "12/9/26, 11:50\u{202f}AM");
    assert_eq!(of("en-US-u-hc-h12-x-dmy"), "9/12/26, 11:50\u{202f}AM");
    assert_eq!(of("en-US-u-hc-h23-x-ymd"), "2026-12-09, 11:50");
}

#[test]
fn a_date_does_not_move_with_the_persons_zone() {
    use crate::time::TimeZone;
    for zone in ["Asia/Tokyo", "America/Denver", "Pacific/Kiritimati"] {
        crate::time::settings::set_zone_for_test(TimeZone::named(zone).expect("a zone"));
        assert_eq!(shown("en-US", &date(day(), DateStyle::Medium)), "Dec 9, 2026", "{zone}");
        assert_eq!(shown("en-US", &time(Time::new(0, 5))), "00:05", "{zone}");
    }
}

#[test]
fn a_time_follows_the_persons_hour_cycle() {
    let at = Time::new(15, 30);
    set_hour_cycle_for_test(HourCycle::H23);
    assert_eq!(in_each(&time(at)), ["15:30", "15:30", "15:30", "١٥:٣٠", "15:30", "15:30"]);
    set_hour_cycle_for_test(HourCycle::H12);
    assert_eq!(shown("en-US", &time(at)), "3:30\u{202f}PM");
    assert_eq!(shown("en-US", &time(Time::new(0, 5))), "12:05\u{202f}AM");
    assert_eq!(shown("de-DE", &time(at)), "3:30\u{202f}PM");
    assert_eq!(shown("ja-JP", &time(at)), "午後3:30");
}

#[test]
fn a_time_leaves_out_the_seconds() {
    set_hour_cycle_for_test(HourCycle::H23);
    assert_eq!(shown("en-US", &time(Time::new(9, 5).with_second(59))), "09:05");
}

#[test]
fn a_weekday_is_written_in_full_or_shortened() {
    let long = |tag| shown(tag, &weekday(Weekday::Wednesday, Width::Long));
    let short = |tag| shown(tag, &weekday(Weekday::Wednesday, Width::Short));
    assert_eq!(
        LANGUAGES.map(long),
        ["Wednesday", "Mittwoch", "mercredi", "الأربعاء", "ब\u{941}धवार", "水曜日"]
    );
    assert_eq!(LANGUAGES.map(short), ["Wed", "Mi", "mer.", "الأربعاء", "ब\u{941}ध", "水"]);
    assert_eq!(shown("en-US", &weekday(Weekday::Sunday, Width::Long)), "Sunday");
    assert_eq!(shown("en-US", &weekday(Weekday::Monday, Width::Long)), "Monday");
}

#[test]
fn a_weekday_is_one_letter_where_the_language_has_one() {
    let narrow = |tag| shown(tag, &weekday(Weekday::Wednesday, Width::Narrow));
    assert_eq!(LANGUAGES.map(narrow), ["W", "M", "M", "ر", "ब\u{941}", "水"]);
}

#[test]
fn a_month_and_day_are_written_with_their_weekday() {
    assert_eq!(
        in_each(&full_month_day(day())),
        [
            "Wednesday, December 9",
            "Mittwoch, 9. Dezember",
            "mercredi 9 décembre",
            "الأربعاء، ٩ ديسمبر",
            "ब\u{941}धवार, 9 दिस\u{902}बर",
            "12月9日水曜日"
        ]
    );
}

#[test]
fn a_month_and_day_are_written_short_in_the_languages_order() {
    let shown = in_each(&month_day(day()));
    assert_eq!([&shown[0], &shown[1], &shown[5]], ["Dec 9", "9. Dez.", "12月9日"]);
}

#[test]
fn a_time_has_its_seconds_where_they_are_asked_for() {
    set_hour_cycle_for_test(HourCycle::H23);
    let at = time_with_seconds(Time::new(15, 30).with_second(7));
    assert_eq!(shown("en-US", &at), "15:30:07");
    assert_eq!(in_words(&at), "15:30:07");
}

#[test]
fn a_month_and_year_are_written_as_the_language_writes_them() {
    assert_eq!(
        in_each(&month_year(day())),
        [
            "December 2026",
            "Dezember 2026",
            "décembre 2026",
            "ديسمبر ٢٠٢٦",
            "दिस\u{902}बर 2026",
            "2026年12月"
        ]
    );
}

#[test]
fn a_month_is_written_alone() {
    assert_eq!(
        in_each(&month(day())),
        ["December", "Dezember", "décembre", "ديسمبر", "दिस\u{902}बर", "12月"]
    );
}

#[test]
fn a_month_and_day_are_written_as_the_language_writes_them() {
    assert_eq!(
        in_each(&long_month_day(day())),
        ["December 9", "9. Dezember", "9 décembre", "٩ ديسمبر", "9 दिस\u{902}बर", "12月9日"]
    );
}

#[test]
fn a_list_joins_its_items_as_the_language_does() {
    assert_eq!(
        in_each(&list(["A", "B", "C"])),
        ["A, B, and C", "A, B und C", "A, B et C", "A وB وC", "A, B और C", "A、B、C"]
    );
    assert_eq!(shown("en-US", &list(["A", "B"])), "A and B");
    assert_eq!(shown("de-DE", &list(["A", "B"])), "A und B");
}

#[test]
fn a_list_of_one_or_none_is_the_item_or_nothing() {
    assert_eq!(shown("en-US", &list(["Ana"])), "Ana");
    assert_eq!(shown("en-US", &list::<[&str; 0]>([])), "");
}

#[test]
fn a_list_keeps_the_items_whole_and_loses_only_the_control_character_that_joins_them() {
    assert_eq!(shown("en-US", &list(["Smith, J.", "O\u{1f}Neil"])), "Smith, J. and ONeil");
    let owned: Vec<String> = vec!["x".to_owned(), "y".to_owned()];
    assert_eq!(shown("en-US", &list(&owned)), "x and y");
}

fn ago(seconds: u64) -> String {
    let now: DateTime = "2026-12-09T12:00:00Z".parse().expect("an instant");
    shown("en-US", &relative(now - Duration::from_secs(seconds), now))
}

fn from_now(seconds: u64) -> String {
    let now: DateTime = "2026-12-09T12:00:00Z".parse().expect("an instant");
    shown("en-US", &relative(now + Duration::from_secs(seconds), now))
}

#[test]
fn a_time_within_the_minute_is_now() {
    assert_eq!(ago(0), "now");
    assert_eq!(ago(59), "now");
    assert_eq!(from_now(0), "now");
    assert_eq!(from_now(59), "now");
}

#[test]
fn a_time_before_is_ago_in_the_largest_whole_unit() {
    assert_eq!(ago(60), "1 minute ago");
    assert_eq!(ago(3 * 60), "3 minutes ago");
    assert_eq!(ago(89 * 60), "1 hour ago");
    assert_eq!(ago(5 * 3600), "5 hours ago");
    assert_eq!(ago(24 * 3600), "1 day ago");
    assert_eq!(ago(2 * 86_400), "2 days ago");
    assert_eq!(ago(14 * 86_400), "2 weeks ago");
    assert_eq!(ago(30 * 86_400), "1 month ago");
    assert_eq!(ago(90 * 86_400), "3 months ago");
    assert_eq!(ago(365 * 86_400), "1 year ago");
    assert_eq!(ago(2 * 365 * 86_400), "2 years ago");
}

#[test]
fn a_time_after_is_in_the_largest_whole_unit() {
    assert_eq!(from_now(60), "in 1 minute");
    assert_eq!(from_now(3 * 60), "in 3 minutes");
    assert_eq!(from_now(2 * 3600), "in 2 hours");
    assert_eq!(from_now(3 * 86_400), "in 3 days");
    assert_eq!(from_now(21 * 86_400), "in 3 weeks");
    assert_eq!(from_now(60 * 86_400), "in 2 months");
    assert_eq!(from_now(800 * 86_400), "in 2 years");
}

#[test]
fn a_distance_counts_in_the_languages_digits_where_the_words_are_untranslated() {
    let now: DateTime = "2026-12-09T12:00:00Z".parse().expect("an instant");
    let text = relative(now - Duration::from_mins(12), now);
    assert_eq!(shown("ar-EG", &text), "١٢ minutes ago");
    assert_eq!(shown("de-DE", &text), "12 minutes ago");
}

#[test]
fn a_translation_replaces_the_words_around_a_relative_time() {
    let mut catalog = Catalog::new();
    catalog.add(
        "de",
        "dukui-format-relative-minutes-ago = { $count ->\n    [one] vor einer Minute\n   *[other] vor { $count } Minuten\n}\n",
    );
    let translations = Translations::new(&["de-DE"], &catalog);
    let now: DateTime = "2026-12-09T12:00:00Z".parse().expect("an instant");
    let at = |minutes| relative(now - Duration::from_mins(minutes), now);
    assert_eq!(translations.format(&at(1)), "vor einer Minute");
    assert_eq!(translations.format(&at(5)).replace(['\u{2068}', '\u{2069}'], ""), "vor 5 Minuten");
}

#[test]
fn a_placeholder_prints_the_number_in_the_languages_digits() {
    let items = Text::message_in("items", "items = { $count } items\n").arg("count", 1234);
    assert_eq!(shown("en-US", &items), "1,234 items");
    assert_eq!(shown("de-DE", &items), "1.234 items");
    assert_eq!(shown("ar-EG", &items), "١٬٢٣٤ items");
}

#[test]
fn nubmer_takes_the_options_of_fluent_s_function() {
    let message = |source: &'static str| Text::message_in("n", source).arg("v", 1234.5678);
    assert_eq!(
        shown("en-US", &message("n = { NUMBER($v, maximumFractionDigits: 1) }\n")),
        "1,234.6"
    );
    assert_eq!(
        shown("en-US", &message("n = { NUMBER($v, minimumFractionDigits: 6) }\n")),
        "1,234.567800"
    );
    assert_eq!(
        shown("en-US", &message("n = { NUMBER($v, useGrouping: \"false\") }\n")),
        "1234.568"
    );
    assert_eq!(shown("en-US", &message("n = { NUMBER($v, maximumFractionDigits: 0) }\n")), "1,235");
    assert_eq!(
        shown("de-DE", &message("n = { NUMBER($v, style: \"percent\") }\n")),
        "123.457 %".replace(' ', "\u{a0}")
    );
    let integer =
        Text::message_in("n", "n = { NUMBER($v, minimumIntegerDigits: 3) }\n").arg("v", 7);
    assert_eq!(shown("en-US", &integer), "007");
}

#[test]
fn datetime_shows_an_instant_in_the_persons_zone_and_a_named_one() {
    use crate::time::TimeZone;
    crate::time::settings::set_zone_for_test(TimeZone::named("America/Denver").expect("a zone"));
    set_hour_cycle_for_test(HourCycle::H23);
    let when = Text::message_in(
        "w",
        "w = { DATETIME($when, dateStyle: \"medium\", timeStyle: \"short\") } | \
         { DATETIME($when, timeStyle: \"short\", timeZone: \"Asia/Tokyo\") } | \
         { DATETIME($when, timeStyle: \"short\", hourCycle: \"h12\") }\n",
    )
    .arg("when", 1_796_817_000_000_i64);
    assert_eq!(shown("en-US", &when), "Dec 9, 2026, 04:50 | 20:50 | 4:50\u{202f}AM");
}

#[test]
fn datetime_gives_back_what_is_no_instant() {
    let text = Text::message_in("w", "w = { DATETIME($when, dateStyle: \"medium\") }\n")
        .arg("when", "soon");
    assert_eq!(shown("en-US", &text), "soon");
    let unknown =
        Text::message_in("w", "w = { DATETIME($when, dateStyle: \"huge\") }\n").arg("when", 0);
    assert_eq!(shown("en-US", &unknown), "0");
}

#[test]
fn the_formats_the_person_chose_win_over_the_language() {
    let catalog = Catalog::new();
    let formats = "de-DE".parse().ok();
    let translations = Translations::formatted_in(&["en-US"], formats, &catalog);
    assert_eq!(translations.format(&number(1234.5)), "1.234,5");
    assert_eq!(
        translations.format(&Text::message("dukui-undo-nothing-to-undo")),
        "There is nothing to undo."
    );
}

#[test]
fn the_test_languages_write_numbers_and_dates_as_american_english_does() {
    for tag in ["en-XA", "ar-XB"] {
        assert_eq!(shown(tag, &number(1234.5)), "1,234.5", "{tag}");
        assert_eq!(shown(tag, &date(day(), DateStyle::Short)), "12/9/26", "{tag}");
    }
}

fn name_in(tag: &str, name: &PersonName, style: NameStyle) -> String {
    i18n::set_person(&[tag.parse().expect("a language tag")]);
    let translations = Translations::new(&[tag], &Catalog::new());
    translations.format(&person_name(name, style))
}

#[test]
fn a_name_is_given_name_first_in_english_and_german() {
    let name = PersonName::new("Hanako", "Tanaka");
    for tag in ["en-US", "de-DE", "fr-FR", "ar-EG"] {
        assert_eq!(name_in(tag, &name, NameStyle::Medium), "Hanako Tanaka", "{tag}");
    }
}

#[test]
fn a_name_of_a_family_first_language_is_family_first_for_a_reader_of_one() {
    let name = PersonName::new("Hanako", "Tanaka").language("ja");
    assert_eq!(name_in("ja-JP", &name, NameStyle::Medium), "Tanaka Hanako");
    assert_eq!(name_in("zh-CN", &name, NameStyle::Medium), "Tanaka Hanako");
    assert_eq!(name_in("en-US", &name, NameStyle::Medium), "Hanako Tanaka");
    assert_eq!(name_in("de-DE", &name, NameStyle::Medium), "Hanako Tanaka");
}

#[test]
fn a_name_with_no_language_follows_the_readers_order() {
    let name = PersonName::new("Hanako", "Tanaka");
    assert_eq!(name_in("ja-JP", &name, NameStyle::Medium), "Tanaka Hanako");
    assert_eq!(name_in("hu-HU", &name, NameStyle::Medium), "Tanaka Hanako");
    assert_eq!(name_in("en-US", &name, NameStyle::Medium), "Hanako Tanaka");
}

#[test]
fn an_english_name_keeps_its_order_for_a_reader_of_a_family_first_language() {
    let name = PersonName::new("Ann", "Lee").language("en");
    assert_eq!(name_in("ja-JP", &name, NameStyle::Medium), "Ann Lee");
}

#[test]
fn a_name_in_han_and_kana_has_no_space_between_its_parts() {
    let name = PersonName::new("花子", "田中").language("ja");
    assert_eq!(name_in("ja-JP", &name, NameStyle::Medium), "田中花子");
    assert_eq!(name_in("en-US", &name, NameStyle::Medium), "花子田中");
    let hangul = PersonName::new("민수", "김").language("ko");
    assert_eq!(name_in("ko-KR", &hangul, NameStyle::Medium), "김민수");
}

#[test]
fn a_long_name_has_its_prefix_middle_names_and_suffix() {
    let name = PersonName::new("Ann", "Lee").middle("Beth Carol").prefix("Dr.").suffix("Jr.");
    assert_eq!(name_in("en-US", &name, NameStyle::Long), "Dr. Ann Beth Carol Lee Jr.");
    assert_eq!(name_in("en-US", &name, NameStyle::Medium), "Ann Lee");
    let family_first = PersonName::new("Hanako", "Tanaka").middle("M").language("ja");
    assert_eq!(name_in("ja-JP", &family_first, NameStyle::Long), "Tanaka Hanako M");
}

#[test]
fn a_short_name_is_the_one_a_culture_uses_alone() {
    let name = PersonName::new("Ann", "Lee");
    assert_eq!(name_in("en-US", &name, NameStyle::Short), "Ann");
    assert_eq!(name_in("en-US", &name.clone().nickname("Annie"), NameStyle::Short), "Annie");
    let japanese = PersonName::new("Hanako", "Tanaka").language("ja");
    assert_eq!(name_in("ja-JP", &japanese, NameStyle::Short), "Tanaka");
    assert_eq!(name_in("en-US", &PersonName::new("", "Lee"), NameStyle::Short), "Lee");
}

#[test]
fn initials_are_the_first_letters_of_the_given_and_family_names_in_order() {
    let name = PersonName::new("ann", "lee");
    assert_eq!(name_in("en-US", &name, NameStyle::Initials), "AL");
    let japanese = PersonName::new("Hanako", "Tanaka").language("ja");
    assert_eq!(name_in("ja-JP", &japanese, NameStyle::Initials), "TH");
    assert_eq!(name_in("en-US", &PersonName::new("Ann", ""), NameStyle::Initials), "A");
    assert_eq!(name_in("en-US", &PersonName::new("Émile", "Zola"), NameStyle::Initials), "ÉZ");
    assert_eq!(
        name_in("en-US", &PersonName::new("E\u{301}mile", "Zola"), NameStyle::Initials),
        "E\u{301}Z"
    );
}

#[test]
fn a_name_held_as_one_string_is_shown_whole() {
    let name = PersonName::from_one("Mary Ann van der Berg");
    for style in [NameStyle::Short, NameStyle::Medium, NameStyle::Long] {
        assert_eq!(name_in("en-US", &name, style), "Mary Ann van der Berg");
        assert_eq!(name_in("ja-JP", &name, style), "Mary Ann van der Berg");
    }
    assert_eq!(name_in("en-US", &name, NameStyle::Initials), "MB");
    assert_eq!(name_in("en-US", &PersonName::from_one("Prince"), NameStyle::Initials), "P");
}

#[test]
fn a_name_is_the_persons_data_and_is_not_translated() {
    let text = person_name(&PersonName::new("Ann", "Lee"), NameStyle::Medium);
    assert_eq!(text, Text::data("Ann Lee"));
}
