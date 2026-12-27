// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dates, times and zones: their arithmetic, the nights the clocks change,
//! their ISO 8601 text, and the day a view reads across midnight.

use std::time::Duration;

use dukui_platform::{Measurement as ToldMeasurement, Temperature as ToldTemperature};

use super::settings::{self, DateOrder, begin_batch, forget_batches, set_zone_for_test};
use super::{Date, DateTime, HourCycle, Time, TimeZone, Weekday};

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).expect("a day of the calendar")
}

fn zone(name: &str) -> TimeZone {
    TimeZone::named(name).expect("a zone the machine has the data of")
}

fn instant(text: &str) -> DateTime {
    text.parse().expect("an instant")
}

#[test]
fn a_day_that_does_not_exist_is_none() {
    assert_eq!(Date::new(2026, 2, 30), None);
    assert_eq!(Date::new(2026, 2, 29), None);
    assert_eq!(Date::new(2026, 13, 1), None);
    assert_eq!(Date::new(2026, 0, 1), None);
    assert_eq!(Date::new(2026, 1, 0), None);
    assert_eq!(Date::new(10_000, 1, 1), None);
    assert_eq!(Date::new(i32::MAX, 1, 1), None);
    assert!(Date::new(2024, 2, 29).is_some());
}

#[test]
fn a_date_reads_its_parts_and_its_weekday() {
    let day = date(2026, 12, 9);
    assert_eq!((day.year(), day.month(), day.day()), (2026, 12, 9));
    assert_eq!(day.weekday(), Weekday::Wednesday);
    assert_eq!(date(1970, 1, 1).weekday(), Weekday::Thursday);
    assert_eq!(day.first_of_month(), date(2026, 12, 1));
}

#[test]
fn a_month_has_the_days_the_calendar_gives_it() {
    assert_eq!(date(2026, 2, 10).days_in_month(), 28);
    assert_eq!(date(2024, 2, 10).days_in_month(), 29);
    assert_eq!(date(1900, 2, 10).days_in_month(), 28);
    assert_eq!(date(2000, 2, 10).days_in_month(), 29);
    assert_eq!(date(2026, 4, 1).days_in_month(), 30);
    assert_eq!(date(2026, 12, 1).days_in_month(), 31);
}

#[test]
fn days_move_across_months_and_years_in_both_directions() {
    assert_eq!(date(2026, 12, 30).plus_days(3), date(2027, 1, 2));
    assert_eq!(date(2026, 3, 1).plus_days(-1), date(2026, 2, 28));
    assert_eq!(date(2024, 3, 1).plus_days(-1), date(2024, 2, 29));
    assert_eq!(date(2026, 12, 9).plus_days(0), date(2026, 12, 9));
}

#[test]
fn days_stop_at_the_ends_of_the_calendar() {
    assert_eq!(date(9999, 12, 31).plus_days(1), date(9999, 12, 31));
    assert_eq!(date(-9999, 1, 1).plus_days(-1), date(-9999, 1, 1));
    assert_eq!(date(2026, 1, 1).plus_days(i64::MAX), date(9999, 12, 31));
    assert_eq!(date(2026, 1, 1).plus_days(i64::MIN), date(-9999, 1, 1));
}

#[test]
fn months_keep_the_day_or_take_the_last_of_a_shorter_month() {
    assert_eq!(date(2026, 1, 31).plus_months(1), date(2026, 2, 28));
    assert_eq!(date(2024, 1, 31).plus_months(1), date(2024, 2, 29));
    assert_eq!(date(2026, 12, 15).plus_months(1), date(2027, 1, 15));
    assert_eq!(date(2026, 3, 31).plus_months(-1), date(2026, 2, 28));
    assert_eq!(date(2026, 1, 15).plus_months(-2), date(2025, 11, 15));
    assert_eq!(date(2026, 1, 1).plus_months(i32::MAX), date(9999, 12, 31));
}

#[test]
fn the_week_starts_on_the_day_asked_for() {
    let wednesday = date(2026, 12, 9);
    assert_eq!(wednesday.start_of_week(Weekday::Monday), date(2026, 12, 7));
    assert_eq!(wednesday.start_of_week(Weekday::Sunday), date(2026, 12, 6));
    assert_eq!(wednesday.start_of_week(Weekday::Saturday), date(2026, 12, 5));
    assert_eq!(wednesday.start_of_week(Weekday::Wednesday), wednesday);
    assert_eq!(wednesday.start_of_week(Weekday::Thursday), date(2026, 12, 3));
    assert_eq!(date(2027, 1, 1).start_of_week(Weekday::Monday), date(2026, 12, 28));
}

#[test]
fn days_between_dates_count_forward_and_back() {
    assert_eq!(date(2026, 12, 9).days_until(date(2026, 12, 9)), 0);
    assert_eq!(date(2026, 12, 9).days_until(date(2026, 12, 25)), 16);
    assert_eq!(date(2026, 12, 25).days_until(date(2026, 12, 9)), -16);
    assert_eq!(date(2024, 2, 28).days_until(date(2024, 3, 1)), 2);
    assert_eq!(date(2026, 2, 28).days_until(date(2026, 3, 1)), 1);
    assert_eq!(date(1970, 1, 1).days_until(date(2000, 3, 1)), 11_017);
    let (first, last) = (date(-9999, 1, 1), date(9999, 12, 31));
    assert_eq!(first.days_until(last), 7_304_483);
    assert_eq!(first.plus_days(7_304_483), last);
}

#[test]
fn days_between_dates_agree_with_moving_by_days() {
    let first = date(1999, 12, 25);
    for days in [-40_000, -366, -1, 0, 1, 59, 60, 365, 366, 36_524, 146_097] {
        assert_eq!(first.days_until(first.plus_days(days)), days);
    }
}

#[test]
fn dates_order_by_the_calendar() {
    let mut days = vec![date(2026, 12, 9), date(2025, 12, 31), date(2026, 1, 2), date(2026, 12, 8)];
    days.sort();
    assert_eq!(days, [date(2025, 12, 31), date(2026, 1, 2), date(2026, 12, 8), date(2026, 12, 9)]);
}

#[test]
fn a_date_reads_and_prints_as_iso_8601() {
    assert_eq!(date(2026, 12, 9).to_string(), "2026-12-09");
    assert_eq!("2026-12-09".parse(), Ok(date(2026, 12, 9)));
    assert_eq!("2024-02-29".parse(), Ok(date(2024, 2, 29)));
    for refused in
        ["", "12/9/2026", "2026-12-9", "2026-02-30", "2026-12-09T10:00:00", "2026-12-09 10:00"]
    {
        assert!(refused.parse::<Date>().is_err(), "{refused:?} reads as a date");
    }
}

#[test]
fn a_time_of_day_is_made_in_a_constant_and_read_back() {
    const REMINDER: Time = Time::new(9, 5);
    assert_eq!((REMINDER.hour(), REMINDER.minute(), REMINDER.second()), (9, 5, 0));
    assert_eq!(Time::MIDNIGHT, Time::new(0, 0));
    assert_eq!(Time::new(23, 59).with_second(59).second(), 59);
    assert_eq!(Time::new(9, 5).with_second(7).with_second(8).second(), 8);
    assert!(Time::new(9, 0) < Time::new(9, 1));
    assert!(Time::new(9, 0).with_second(1) > Time::new(9, 0));
}

#[test]
#[should_panic(expected = "an hour is from 0 to 23")]
fn an_hour_out_of_range_panics() {
    let _ = Time::new(24, 0);
}

#[test]
#[should_panic(expected = "a minute is from 0 to 59")]
fn a_minute_out_of_range_panics() {
    let _ = Time::new(0, 60);
}

#[test]
#[should_panic(expected = "a second is from 0 to 59")]
fn a_second_out_of_range_panics() {
    let _ = Time::MIDNIGHT.with_second(60);
}

#[test]
fn a_time_of_day_reads_and_prints_as_iso_8601() {
    assert_eq!(Time::new(9, 0).to_string(), "09:00");
    assert_eq!(Time::new(9, 0).with_second(30).to_string(), "09:00:30");
    assert_eq!("09:00".parse(), Ok(Time::new(9, 0)));
    assert_eq!("23:59:59".parse(), Ok(Time::new(23, 59).with_second(59)));
    for refused in
        ["", "9:00", "09", "24:00", "09:60", "09:00:60", "09:00:30:00", "09:00 PM", "+9:00"]
    {
        assert!(refused.parse::<Time>().is_err(), "{refused:?} reads as a time");
    }
}

#[test]
fn a_zone_is_found_by_its_name_and_only_by_a_name_the_data_has() {
    let denver = zone("America/Denver");
    assert_eq!(denver.name(), "America/Denver");
    assert_eq!(denver.to_string(), "America/Denver");
    assert_eq!(TimeZone::named("America/Denver"), Some(denver));
    assert_eq!(TimeZone::named("UTC"), Some(TimeZone::UTC));
    assert_eq!(TimeZone::named("Mars/Olympus_Mons"), None);
    assert_eq!(TimeZone::named(""), None);
    assert_eq!(TimeZone::named("America/"), None);
    assert_eq!(TimeZone::named("../../etc/passwd"), None);
    assert_eq!(TimeZone::named("/etc/passwd"), None);
}

#[test]
fn zones_order_by_name_whatever_order_they_were_loaded_in() {
    let (tokyo, berlin, denver) =
        (zone("Asia/Tokyo"), zone("Europe/Berlin"), zone("America/Denver"));
    let mut zones = [tokyo, berlin, denver];
    zones.sort();
    assert_eq!(zones, [denver, tokyo, berlin]);
}

#[test]
fn a_zone_reads_from_its_name() {
    assert_eq!("Europe/Berlin".parse(), Ok(zone("Europe/Berlin")));
    assert!("Europe/Atlantis".parse::<TimeZone>().is_err());
}

#[test]
fn a_weekday_and_an_hour_cycle_read_what_they_print() {
    for weekday in [Weekday::Monday, Weekday::Wednesday, Weekday::Sunday] {
        assert_eq!(weekday.to_string().parse(), Ok(weekday));
    }
    assert_eq!("friday".parse(), Ok(Weekday::Friday));
    assert!("Fri".parse::<Weekday>().is_err());
    assert!(Weekday::Monday < Weekday::Sunday);
    for cycle in [HourCycle::H12, HourCycle::H23] {
        assert_eq!(cycle.to_string().parse(), Ok(cycle));
    }
    assert!("h24".parse::<HourCycle>().is_err());
}

#[test]
fn a_skipped_time_moves_forward_by_the_gap_in_denver() {
    let denver = zone("America/Denver");
    // At 2:00 on 2026-03-08 the clocks go to 3:00, so 2:30 does not happen.
    let day = date(2026, 3, 8);
    assert_eq!(day.at_in(Time::new(2, 30), denver), instant("2026-03-08T09:30:00Z"));
    assert_eq!(day.at_in(Time::new(2, 30), denver).time_in(denver), Time::new(3, 30));
    assert_eq!(day.at_in(Time::new(1, 59), denver), instant("2026-03-08T08:59:00Z"));
    assert_eq!(day.at_in(Time::new(3, 0), denver), instant("2026-03-08T09:00:00Z"));
}

#[test]
fn a_repeated_time_takes_the_earlier_in_denver() {
    let denver = zone("America/Denver");
    // At 2:00 on 2026-11-01 the clocks go back to 1:00, so 1:30 happens twice.
    let day = date(2026, 11, 1);
    assert_eq!(day.at_in(Time::new(1, 30), denver), instant("2026-11-01T07:30:00Z"));
    assert_eq!(day.at_in(Time::new(0, 59), denver), instant("2026-11-01T06:59:00Z"));
    assert_eq!(day.at_in(Time::new(2, 0), denver), instant("2026-11-01T09:00:00Z"));
}

#[test]
fn a_skipped_time_moves_forward_by_the_gap_in_berlin() {
    let berlin = zone("Europe/Berlin");
    let day = date(2026, 3, 29);
    assert_eq!(day.at_in(Time::new(2, 30), berlin), instant("2026-03-29T01:30:00Z"));
    assert_eq!(day.at_in(Time::new(2, 30), berlin).time_in(berlin), Time::new(3, 30));
}

#[test]
fn a_repeated_time_takes_the_earlier_in_berlin() {
    let berlin = zone("Europe/Berlin");
    let day = date(2026, 10, 25);
    assert_eq!(day.at_in(Time::new(2, 30), berlin), instant("2026-10-25T00:30:00Z"));
    assert_eq!(day.at_in(Time::new(3, 0), berlin), instant("2026-10-25T02:00:00Z"));
}

#[test]
fn a_gap_of_thirty_minutes_moves_a_skipped_time_by_thirty_minutes_in_lord_howe() {
    let lord_howe = zone("Australia/Lord_Howe");
    // At 2:00 on 2026-10-04 the clocks go to 2:30: 2:15 does not happen.
    let day = date(2026, 10, 4);
    let skipped = day.at_in(Time::new(2, 15), lord_howe);
    assert_eq!(skipped, instant("2026-10-03T15:45:00Z"));
    assert_eq!(skipped.time_in(lord_howe), Time::new(2, 45));
    assert_eq!(day.at_in(Time::new(2, 30), lord_howe), instant("2026-10-03T15:30:00Z"));
    assert_eq!(day.at_in(Time::new(1, 59), lord_howe), instant("2026-10-03T15:29:00Z"));
}

#[test]
fn a_repeated_half_hour_takes_the_earlier_in_lord_howe() {
    let lord_howe = zone("Australia/Lord_Howe");
    // At 2:00 on 2026-04-05 the clocks go back to 1:30: 1:45 happens twice.
    let day = date(2026, 4, 5);
    assert_eq!(day.at_in(Time::new(1, 45), lord_howe), instant("2026-04-04T14:45:00Z"));
    assert_eq!(day.at_in(Time::new(1, 15), lord_howe), instant("2026-04-04T14:15:00Z"));
    assert_eq!(day.at_in(Time::new(2, 0), lord_howe), instant("2026-04-04T15:30:00Z"));
}

#[test]
fn a_zone_with_no_clock_change_has_each_time_once() {
    let kolkata = zone("Asia/Kolkata");
    for (month, day) in [(3, 8), (3, 29), (10, 4), (10, 25), (11, 1)] {
        let when = date(2026, month, day).at_in(Time::new(2, 30), kolkata);
        assert_eq!(when.time_in(kolkata), Time::new(2, 30));
        assert_eq!(when.date_in(kolkata), date(2026, month, day));
    }
    let when = date(2026, 3, 8).at_in(Time::new(2, 30), kolkata);
    assert_eq!(when, instant("2026-03-07T21:00:00Z"));
}

#[test]
fn the_start_of_a_day_is_midnight_in_the_zone_it_is_asked_in() {
    let tokyo = zone("Asia/Tokyo");
    assert_eq!(date(2026, 12, 9).at_in(Time::MIDNIGHT, tokyo), instant("2026-12-08T15:00:00Z"));
    assert_eq!(
        date(2026, 12, 9).at_in(Time::MIDNIGHT, TimeZone::UTC),
        instant("2026-12-09T00:00:00Z")
    );
}

#[test]
fn a_day_at_the_end_of_the_calendar_gives_the_last_instant_there_is() {
    let last = date(9999, 12, 31).at_in(Time::new(23, 59), zone("Asia/Tokyo"));
    assert_eq!(last.to_string(), "9999-12-30T22:00:00.999999999Z");
    let first = date(-9999, 1, 1).at_in(Time::MIDNIGHT, zone("America/Denver"));
    assert_eq!(first.to_string(), "-009999-01-02T01:59:59Z");
}

#[test]
fn an_instant_shows_the_date_and_time_of_the_persons_zone() {
    set_zone_for_test(zone("America/Denver"));
    let when = instant("2026-12-09T03:30:00Z");
    assert_eq!(when.date(), date(2026, 12, 8));
    assert_eq!(when.time(), Time::new(20, 30));
    assert_eq!(when.weekday(), Weekday::Tuesday);
    assert_eq!(when.date_in(zone("Asia/Tokyo")), date(2026, 12, 9));
    assert_eq!(when.time_in(zone("Asia/Tokyo")), Time::new(12, 30));
    set_zone_for_test(zone("Asia/Tokyo"));
    assert_eq!(when.date(), date(2026, 12, 9));
}

#[test]
fn a_date_at_a_time_reads_the_persons_zone() {
    set_zone_for_test(zone("America/Denver"));
    assert_eq!(date(2026, 12, 9).at(Time::new(9, 0)), instant("2026-12-09T16:00:00Z"));
    set_zone_for_test(zone("Europe/Berlin"));
    assert_eq!(date(2026, 12, 9).at(Time::new(9, 0)), instant("2026-12-09T08:00:00Z"));
}

#[test]
fn an_instant_moves_by_a_duration_and_stops_at_the_ends() {
    let when = instant("2026-12-12T11:32:00Z");
    let minute = Duration::from_secs(60);
    assert_eq!(when + minute, instant("2026-12-12T11:33:00Z"));
    assert_eq!(when - minute, instant("2026-12-12T11:31:00Z"));
    assert_eq!(when.plus(minute).minus(minute), when);
    assert_eq!(
        instant("9999-12-30T00:00:00Z").plus(Duration::from_hours(48)).to_string(),
        "9999-12-30T22:00:00.999999999Z"
    );
    assert_eq!(
        instant("-009999-01-03T00:00:00Z").minus(Duration::from_hours(48)).to_string(),
        "-009999-01-02T01:59:59Z"
    );
}

#[test]
fn one_instant_minus_another_is_the_time_between_or_zero() {
    let (earlier, later) = (instant("2026-12-12T11:32:00Z"), instant("2026-12-12T11:34:30Z"));
    assert_eq!(later - earlier, Duration::from_secs(150));
    assert_eq!(earlier - later, Duration::ZERO);
}

#[test]
fn every_type_is_written_to_json_as_its_iso_8601_text_and_read_back() {
    fn round_trip<T>(value: &T, text: &str)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("it is written");
        assert_eq!(json, format!("\"{text}\""));
        assert_eq!(serde_json::from_str::<T>(&json).expect("it is read"), *value);
    }
    round_trip(&date(2026, 12, 9), "2026-12-09");
    round_trip(&Time::new(9, 0).with_second(30), "09:00:30");
    round_trip(&instant("2026-12-08T04:58:00Z"), "2026-12-08T04:58:00Z");
    round_trip(&zone("America/Denver"), "America/Denver");
    round_trip(&Weekday::Friday, "Friday");
    round_trip(&HourCycle::H12, "H12");
}

#[test]
fn a_text_that_is_not_the_type_does_not_read_from_json() {
    assert!(serde_json::from_str::<Date>("\"12/9/2026\"").is_err());
    assert!(serde_json::from_str::<Date>("20261209").is_err());
    assert!(serde_json::from_str::<DateTime>("\"2026-12-08T04:58:00\"").is_err());
    assert!(serde_json::from_str::<TimeZone>("\"Mars/Olympus_Mons\"").is_err());
}

#[test]
fn an_instant_with_no_offset_does_not_read() {
    assert!("2026-12-08T04:58:00".parse::<DateTime>().is_err());
    assert_eq!(instant("2026-12-08T04:58:00-07:00"), instant("2026-12-08T11:58:00Z"));
}

#[test]
fn today_is_the_local_date_of_the_batch_and_changes_at_local_midnight() {
    forget_batches();
    set_zone_for_test(zone("America/Denver"));
    // 23:59 on the 8th in Denver.
    begin_batch(instant("2026-12-09T06:59:00Z"));
    assert_eq!(settings::today(), date(2026, 12, 8));
    assert_eq!(settings::now(), instant("2026-12-09T06:59:00Z"));
    // One minute later it is the 9th, though it is the 9th in UTC already.
    begin_batch(instant("2026-12-09T07:00:00Z"));
    assert_eq!(settings::today(), date(2026, 12, 9));
}

#[test]
fn a_batch_says_when_the_day_changed_and_only_then() {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    assert!(
        !begin_batch(instant("2026-12-09T23:58:00Z")).changed(),
        "the first batch has no day before it"
    );
    assert!(!begin_batch(instant("2026-12-09T23:59:00Z")).changed());
    assert!(begin_batch(instant("2026-12-10T00:00:00Z")).changed());
    assert!(!begin_batch(instant("2026-12-10T00:01:00Z")).changed());
}

#[test]
fn a_batch_says_when_the_zone_or_a_setting_changed() {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    let when = instant("2026-12-09T12:00:00Z");
    assert!(!begin_batch(when).changed());
    set_zone_for_test(zone("Asia/Tokyo"));
    assert!(begin_batch(when).changed(), "the zone changed and the date with it");
    assert!(!begin_batch(when).changed());
    settings::set_hour_cycle_for_test(HourCycle::H12);
    assert!(begin_batch(when).changed());
    set_zone_for_test(zone("Asia/Kolkata"));
    assert!(begin_batch(when).changed(), "the zone changed though the date did not");
}

#[test]
fn a_zone_that_moves_the_clock_across_a_day_changes_the_day() {
    forget_batches();
    set_zone_for_test(zone("Europe/Berlin"));
    let when = instant("2026-12-09T23:30:00Z");
    begin_batch(when);
    assert_eq!(settings::today(), date(2026, 12, 10));
    set_zone_for_test(zone("America/Denver"));
    assert!(begin_batch(when).changed());
    assert_eq!(settings::today(), date(2026, 12, 9));
}

#[test]
fn the_settings_are_iso_8601_until_the_platform_reports_others() {
    let given = std::thread::spawn(settings::time_settings).join().expect("it runs");
    assert_eq!(given.hour_cycle(), HourCycle::H23);
    assert_eq!(given.first_day(), Weekday::Sunday);
    assert_eq!(given.measurement(), super::Measurement::Metric);
    assert_eq!(given.temperature(), super::Temperature::Celsius);
}

#[test]
fn the_formats_tag_says_the_clock_the_week_and_the_order_of_a_date() {
    let of = |formats: &str| {
        settings::report(formats, ToldMeasurement::Uk, ToldTemperature::Fahrenheit);
        let told = settings::time_settings();
        assert_eq!(told.measurement(), super::Measurement::Uk);
        assert_eq!(told.temperature(), super::Temperature::Fahrenheit);
        (told.hour_cycle(), told.first_day(), told.date_order())
    };
    let (twelve, all) = (HourCycle::H12, HourCycle::H23);
    assert_eq!(of("en-US-u-hc-h12-fw-sun"), (twelve, Weekday::Sunday, None));
    let year_first = Some(DateOrder::Year);
    assert_eq!(of("sv-SE-u-fw-sat-hc-h23-x-ymd"), (all, Weekday::Saturday, year_first));
    assert_eq!(of("EN-GB-U-HC-H12-X-DMY"), (twelve, Weekday::Monday, Some(DateOrder::Day)));
    // What is not said, and what is not known, is as ISO 8601 has it.
    let plain = (all, Weekday::Monday, None);
    for formats in [
        "de-DE",
        "u-hc-h12",
        "de-u-hc",
        "de-u-hc-fw-h12",
        "de-t-hc-h12",
        "de-u-hc-late-fw-any",
        "de-x-u-hc-h12",
        "--",
        "de-u--é",
    ] {
        assert_eq!(of(formats), plain, "{formats}");
    }
    // A week that is not said is that of the United States in its English,
    // which is also what an app writes in for a person nothing is known of.
    for formats in ["", "en-US", "en-US-u-hc-h23", "EN-us"] {
        assert_eq!(of(formats), (all, Weekday::Sunday, None), "{formats}");
    }
    assert_eq!(of("en-US-u-fw-mon").1, Weekday::Monday);
}

#[test]
fn the_formats_tag_says_in_what_steps_a_size_is_counted() {
    let of = |formats: &str| {
        settings::report(formats, ToldMeasurement::Metric, ToldTemperature::Celsius);
        let told = settings::time_settings();
        (told.binary_sizes(), told.date_order())
    };
    assert_eq!(of("en-US"), (false, None));
    assert_eq!(of("en-US-u-hc-h12-x-kib"), (true, None));
    assert_eq!(of("de-DE-u-hc-h23-x-dmy-kib"), (true, Some(DateOrder::Day)));
    assert_eq!(of("de-DE-x-dmy-other"), (false, Some(DateOrder::Day)));
}

#[test]
fn a_tag_is_its_locale_and_the_extensions_after_it() {
    for (tag, parts) in [
        ("en-US-u-hc-h12-x-ymd", ("en-US", "-u-hc-h12-x-ymd")),
        ("zh-Hant-TW-x-dmy", ("zh-Hant-TW", "-x-dmy")),
        ("de", ("de", "")),
        ("", ("", "")),
        ("u-hc", ("u-hc", "")),
    ] {
        assert_eq!(settings::locale_and_extensions(tag), parts, "{tag}");
    }
}

#[test]
fn a_batch_says_when_the_window_server_told_of_another_clock() {
    forget_batches();
    let when = instant("2026-12-09T12:00:00Z");
    let told = |formats| {
        settings::report(formats, ToldMeasurement::Metric, ToldTemperature::Celsius);
        begin_batch(when).changed()
    };
    assert!(!told("en-US-u-hc-h23"), "the first batch");
    assert!(told("en-US-u-hc-h12"));
    assert!(!told("en-US-u-hc-h12"));
    assert!(told("en-US-u-hc-h12-x-ymd"));
}

#[test]
fn threads_that_name_the_same_zone_at_once_get_one_zone() {
    let names = ["Asia/Tokyo", "Pacific/Auckland", "America/Sao_Paulo"];
    let found: Vec<Vec<TimeZone>> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8).map(|_| scope.spawn(|| names.map(zone).to_vec())).collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("a thread that names zones"))
            .collect()
    });
    assert!(found.windows(2).all(|pair| pair[0] == pair[1]), "{found:?}");
    assert_eq!(found[0].iter().map(|zone| zone.name()).collect::<Vec<_>>(), names);
}
