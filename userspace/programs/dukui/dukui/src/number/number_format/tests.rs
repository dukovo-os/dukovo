// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{NumberError, NumberFormat, NumberStyle};
use crate::{Currency, Decimal, Reason as _, Text};

fn d(text: &str) -> Decimal {
    Decimal::parse(text).unwrap()
}

fn euros() -> NumberFormat<Decimal> {
    NumberFormat::currency(Currency::EUR).range(Decimal::from(0)..=Decimal::from(10_000))
}

#[test]
fn a_value_inside_the_range_is_accepted_ends_included() {
    for value in [d("0"), d("12.50"), d("9999.99"), d("10000"), d("10000.00")] {
        assert_eq!(euros().check(value), Ok(()), "{value}");
    }
}

#[test]
fn a_value_outside_the_range_is_refused_with_the_range() {
    let refused = NumberError::Range { min: 0.0, max: 10_000.0 };
    for value in [d("-0.01"), d("10000.01"), Decimal::MAX, Decimal::MIN] {
        assert_eq!(euros().check(value), Err(refused), "{value}");
    }
}

#[test]
fn an_error_prints_its_message_and_arguments_for_developers() {
    assert_eq!(NumberError::NotANumber.to_string(), "dukui-number-not-a-number");
    assert_eq!(
        NumberError::Range { min: 0.0, max: 10_000.5 }.to_string(),
        "dukui-number-range (min: 0, max: 10000.5)"
    );
    assert_eq!(
        NumberError::PercentRange { min: 0.0, max: 1.0 }.to_string(),
        "dukui-number-percent-range (min: 0, max: 1)"
    );
}

#[test]
fn the_reason_names_the_range_for_the_formatter() {
    let reason = NumberError::Range { min: 0.0, max: 10_000.0 }.reason();
    assert_eq!(reason, Text::message("dukui-number-range").arg("min", 0.0).arg("max", 10_000.0));
}

#[test]
fn every_message_is_in_the_english_file_with_its_arguments() {
    // Fluent wraps each argument in direction marks; the format of the
    // numbers themselves is the formatter's.
    let english =
        |error: NumberError| error.reason().in_english().replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(english(NumberError::NotANumber), "Enter a number.");
    let range = english(NumberError::Range { min: 1.0, max: 12.0 });
    assert!(range.starts_with("Enter a number from 1 to 12"), "{range}");
    let percent = english(NumberError::PercentRange { min: 0.0, max: 1.0 });
    assert!(percent.starts_with("Enter a percentage from "), "{percent}");
}

#[test]
fn a_percentage_names_its_range_as_fractions() {
    let format = NumberFormat::<f64>::percent().range(0.0..=1.0);
    assert_eq!(format.check(0.25), Ok(()));
    let refused = format.check(1.5).unwrap_err();
    assert_eq!(refused, NumberError::PercentRange { min: 0.0, max: 1.0 });
    assert_eq!(
        refused.reason(),
        Text::message("dukui-number-percent-range").arg("min", 0.0).arg("max", 1.0)
    );
}

#[test]
fn a_float_that_is_not_a_number_is_refused_with_or_without_a_range() {
    assert_eq!(NumberFormat::<f64>::decimal(2).check(f64::NAN), Err(NumberError::NotANumber));
    let ranged = NumberFormat::<f64>::decimal(2).range(0.0..=1.0);
    assert_eq!(ranged.check(f64::NAN), Err(NumberError::NotANumber));
    assert!(ranged.check(f64::INFINITY).is_err());
    assert_eq!(NumberFormat::<f64>::decimal(2).check(f64::INFINITY), Ok(()));
}

#[test]
fn without_a_range_every_number_is_accepted() {
    assert_eq!(NumberFormat::<i64>::integer().check(i64::MIN), Ok(()));
    assert_eq!(NumberFormat::<u8>::integer().check(255), Ok(()));
    assert_eq!(NumberFormat::<Decimal>::decimal(2).check(Decimal::MAX), Ok(()));
}

#[test]
fn an_integer_field_has_integer_bounds() {
    let format = NumberFormat::integer().range(-5..=5_i32);
    assert_eq!(format.check(-5), Ok(()));
    assert_eq!(format.check(5), Ok(()));
    assert_eq!(format.check(6), Err(NumberError::Range { min: -5.0, max: 5.0 }));
    assert_eq!(format.bounds(), Some(-5..=5));
    assert_eq!(NumberFormat::<i32>::integer().bounds(), None);
}

#[test]
fn the_style_is_what_the_constructor_made() {
    assert_eq!(NumberFormat::<f64>::decimal(3).style(), NumberStyle::Decimal { places: 3 });
    assert_eq!(
        NumberFormat::<Decimal>::currency(Currency::JPY).style(),
        NumberStyle::Currency(Currency::JPY)
    );
    assert_eq!(NumberFormat::<f64>::percent().style(), NumberStyle::Percent);
    assert_eq!(NumberFormat::<u32>::integer().style(), NumberStyle::Integer);
}

#[test]
fn a_step_defaults_to_the_last_place_of_the_style() {
    assert_eq!(NumberFormat::<Decimal>::currency(Currency::EUR).increment(), d("0.01"));
    assert_eq!(NumberFormat::<Decimal>::currency(Currency::JPY).increment(), d("1"));
    assert_eq!(NumberFormat::<Decimal>::currency(Currency::KWD).increment(), d("0.001"));
    assert_eq!(NumberFormat::<Decimal>::currency(Currency::XXX).increment(), d("0.01"));
    assert_eq!(NumberFormat::<Decimal>::decimal(3).increment(), d("0.001"));
    assert_eq!(NumberFormat::<f64>::decimal(1).increment().to_bits(), 0.1_f64.to_bits());
    assert_eq!(NumberFormat::<f64>::percent().increment().to_bits(), 0.01_f64.to_bits());
    assert_eq!(NumberFormat::<i32>::integer().increment(), 1);
    assert_eq!(NumberFormat::<u8>::decimal(2).increment(), 1);
}

#[test]
fn a_step_of_its_own_replaces_the_default() {
    let format = NumberFormat::<Decimal>::currency(Currency::EUR).step(d("0.50"));
    assert_eq!(format.increment(), d("0.50"));
    assert_eq!(format.stepped(d("1.25"), true).to_string(), "1.75");
    assert_eq!(format.stepped(d("1.25"), false).to_string(), "0.75");
}

#[test]
fn stepping_stops_at_the_ends_of_the_range() {
    let format = NumberFormat::integer().range(0..=10_i32).step(4);
    assert_eq!(format.stepped(8, true), 10);
    assert_eq!(format.stepped(2, false), 0);
    assert_eq!(format.stepped(5, true), 9);
    // A value outside the range comes back in with one press.
    assert_eq!(format.stepped(-20, true), 0);
    assert_eq!(format.stepped(20, false), 10);
}

#[test]
fn stepping_stops_at_the_ends_of_the_type() {
    assert_eq!(NumberFormat::<u8>::integer().stepped(0, false), 0);
    assert_eq!(NumberFormat::<i8>::integer().step(10).stepped(120, true), 127);
    assert_eq!(NumberFormat::<f64>::decimal(0).step(1e308).stepped(1.5e308, true), f64::MAX);
    assert_eq!(NumberFormat::<Decimal>::decimal(0).stepped(Decimal::MAX, true), Decimal::MAX);
}

#[test]
fn a_range_may_be_one_value() {
    let format = NumberFormat::integer().range(3..=3_u8);
    assert_eq!(format.check(3), Ok(()));
    assert!(format.check(4).is_err());
}

#[test]
#[should_panic(expected = "a number format's range must run from its smaller end to its larger")]
fn a_range_from_the_larger_end_to_the_smaller_panics() {
    let (larger, smaller) = (5_i32, 1);
    let _ = NumberFormat::integer().range(larger..=smaller);
}

#[test]
#[should_panic(expected = "a number format's range must run from its smaller end to its larger")]
fn a_range_with_a_float_that_is_not_a_number_panics() {
    let _ = NumberFormat::<f64>::decimal(2).range(0.0..=f64::NAN);
}

#[test]
fn a_bound_shows_all_the_digits_it_has() {
    let english =
        |error: NumberError| error.reason().in_english().replace(['\u{2068}', '\u{2069}'], "");
    let refused = NumberFormat::<f64>::decimal(4).range(0.0005..=1.5).check(2.0).unwrap_err();
    assert_eq!(english(refused), "Enter a number from 0.0005 to 1.5.");
    let percent = NumberFormat::<f64>::percent().range(0.0005..=1.0).check(2.0).unwrap_err();
    assert_eq!(english(percent), "Enter a percentage from 0.05% to 100%.");
}

#[test]
#[should_panic(expected = "a number format's step of 0 is no length")]
fn a_step_of_zero_is_a_bug() {
    let _ = NumberFormat::<i32>::integer().step(0);
}

#[test]
#[should_panic(expected = "a number format's step of -0.5 is no length")]
fn a_negative_step_is_a_bug() {
    let _ = NumberFormat::<f64>::decimal(2).step(-0.5);
}

#[test]
#[should_panic(expected = "is no length")]
fn a_step_that_is_not_a_number_is_a_bug() {
    let _ = NumberFormat::<f64>::decimal(2).step(f64::NAN);
}
