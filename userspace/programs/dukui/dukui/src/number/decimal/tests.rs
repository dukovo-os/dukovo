// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::{Decimal, MAGNITUDE_LIMIT, ParseDecimalError};
use crate::folder::{FolderType, TypeRef, Types};
use crate::{CommandArg, Number};

fn d(text: &str) -> Decimal {
    Decimal::parse(text).unwrap_or_else(|| panic!("{text:?} is a decimal"))
}

fn hash_of(value: Decimal) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn a_value_prints_with_the_places_it_was_made_with() {
    assert_eq!(Decimal::new(1250, 2).unwrap().to_string(), "12.50");
    assert_eq!(Decimal::new(-5, 3).unwrap().to_string(), "-0.005");
    assert_eq!(Decimal::new(7, 0).unwrap().to_string(), "7");
    assert_eq!(Decimal::new(0, 4).unwrap().to_string(), "0.0000");
    assert_eq!(d("007.100").to_string(), "7.100");
}

#[test]
fn width_and_sign_flags_apply_to_the_whole_number() {
    assert_eq!(format!("{:>8}", d("12.50")), "   12.50");
    assert_eq!(format!("{:08}", d("-1.5")), "-00001.5");
    assert_eq!(format!("{:+}", d("2")), "+2");
}

#[test]
fn debug_names_the_type_and_shows_the_text() {
    assert_eq!(format!("{:?}", d("12.50")), "Decimal(12.50)");
}

#[test]
fn the_digits_of_96_bits_are_the_limit_of_a_mantissa() {
    let largest = MAGNITUDE_LIMIT - 1;
    assert_eq!(Decimal::new(i128::try_from(largest).unwrap(), 0), Some(Decimal::MAX));
    assert_eq!(Decimal::new(-i128::try_from(largest).unwrap(), 0), Some(Decimal::MIN));
    assert_eq!(Decimal::new(i128::try_from(MAGNITUDE_LIMIT).unwrap(), 0), None);
    assert_eq!(Decimal::new(i128::MIN, 0), None);
    assert_eq!(Decimal::MAX.to_string(), "79228162514264337593543950335");
}

#[test]
fn a_scale_past_28_is_refused() {
    assert!(Decimal::new(1, 28).is_some());
    assert_eq!(Decimal::new(1, 29), None);
    assert_eq!(Decimal::new(1, u32::MAX), None);
}

#[test]
fn parse_reads_digits_a_sign_and_one_point() {
    for (text, shown) in [
        ("12.50", "12.50"),
        ("-12", "-12"),
        ("0", "0"),
        (".5", "0.5"),
        ("5.", "5"),
        ("-.25", "-0.25"),
        ("00012", "12"),
        ("0.0000000000000000000000000001", "0.0000000000000000000000000001"),
    ] {
        assert_eq!(d(text).to_string(), shown, "{text:?}");
    }
}

#[test]
fn parse_refuses_what_is_not_a_plain_decimal() {
    for text in [
        "", "-", ".", "-.", "+1", "1,5", "1 000", " 1", "1 ", "1.2.3", "--1", "1-", "1e3", "NaN",
        "inf", "٣", "0x10", "1_000",
    ] {
        assert_eq!(Decimal::parse(text), None, "{text:?}");
    }
}

#[test]
fn parse_refuses_what_does_not_fit() {
    assert!(Decimal::parse("79228162514264337593543950335").is_some());
    assert_eq!(Decimal::parse("79228162514264337593543950336"), None);
    assert!(Decimal::parse("-79228162514264337593543950335").is_some());
    assert_eq!(Decimal::parse("-79228162514264337593543950336"), None);
    assert!(Decimal::parse("0.0000000000000000000000000001").is_some());
    assert_eq!(Decimal::parse("0.00000000000000000000000000001"), None);
    // Leading zeros are not digits of the magnitude.
    assert!(Decimal::parse(&format!("{}1", "0".repeat(200))).is_some());
}

#[test]
fn negative_zero_reads_zero() {
    for text in ["-0", "-0.0", "-0.00"] {
        let zero = d(text);
        assert!(!zero.to_string().starts_with('-'), "{text:?}");
        assert_eq!(zero, d("0"));
    }
    assert_eq!(Decimal::new(0, 2), Some(d("0.00")));
    assert_eq!(d("-0.5").round(0).to_string(), "0");
    assert_eq!((d("0.5") - d("0.5")).to_string(), "0.0");
    assert_eq!((d("-1") * d("0")).to_string(), "0");
    assert_eq!(Decimal::from(0_i8).to_string(), "0");
}

#[test]
fn equal_numbers_are_equal_and_hash_alike_whatever_their_scale() {
    assert_eq!(d("1.50"), d("1.5"));
    assert_eq!(hash_of(d("1.50")), hash_of(d("1.5")));
    assert_eq!(hash_of(d("100")), hash_of(d("100.000")));
    assert_eq!(hash_of(d("0.00")), hash_of(d("-0")));
    assert_ne!(hash_of(d("1.5")), hash_of(d("-1.5")));
    assert_ne!(hash_of(d("1.5")), hash_of(d("1.6")));
}

#[test]
fn numbers_order_by_value_across_signs_and_scales() {
    let mut numbers = [d("2"), d("-1.5"), d("0.0000000000000000000000000001"), d("-2"), d("1.99")];
    numbers.sort();
    let sorted: Vec<_> = numbers.iter().map(ToString::to_string).collect();
    assert_eq!(sorted, ["-2", "-1.5", "0.0000000000000000000000000001", "1.99", "2"]);
    assert!(Decimal::MIN < d("-0.0000000000000000000000000001"));
    assert!(Decimal::MAX > d("79228162514264337593543950334"));
}

#[test]
fn a_sum_keeps_the_larger_scale() {
    assert_eq!((d("1.5") + d("2.25")).to_string(), "3.75");
    assert_eq!((d("1.10") + d("2.2")).to_string(), "3.30");
    assert_eq!((d("0.1") + d("0.2")).to_string(), "0.3");
    assert_eq!((d("1.50") - d("1.5")).to_string(), "0.00");
    assert_eq!((d("1") - d("2.5")).to_string(), "-1.5");
    assert_eq!((d("-1") - d("-2.5")).to_string(), "1.5");
    assert_eq!((d("-3") + d("1")).to_string(), "-2");
}

#[test]
fn a_sum_at_the_limit_fits_and_one_past_it_does_not() {
    assert_eq!(Decimal::MAX.checked_add(d("0")), Some(Decimal::MAX));
    assert_eq!(Decimal::MAX.checked_add(d("1")), None);
    assert_eq!(Decimal::MAX.checked_add(d("0.1")), None);
    assert_eq!(Decimal::MIN.checked_sub(d("1")), None);
    assert_eq!(Decimal::MAX.checked_add(Decimal::MIN), Some(d("0")));
    assert_eq!(Decimal::MAX.checked_sub(Decimal::MAX), Some(d("0")));
    assert_eq!(
        d("1").checked_sub(Decimal::MAX).map(|value| value.to_string()).as_deref(),
        Some("-79228162514264337593543950334")
    );
}

#[test]
#[should_panic(expected = "the sum of 79228162514264337593543950335 and 1 overflows")]
fn adding_past_the_limit_panics() {
    let _ = Decimal::MAX + d("1");
}

#[test]
#[should_panic(expected = "the difference of -79228162514264337593543950335 and 1 overflows")]
fn subtracting_past_the_limit_panics() {
    let _ = Decimal::MIN - d("1");
}

#[test]
#[should_panic(expected = "the product of 79228162514264337593543950335 and 2 overflows")]
fn multiplying_past_the_limit_panics() {
    let _ = Decimal::MAX * d("2");
}

#[test]
fn a_product_has_the_sum_of_the_scales() {
    assert_eq!((d("12.50") * d("1.5")).to_string(), "18.750");
    assert_eq!((d("0.1") * d("0.1")).to_string(), "0.01");
    assert_eq!((d("-2") * d("3.5")).to_string(), "-7.0");
    assert_eq!((d("-2") * d("-3")).to_string(), "6");
    assert_eq!(Decimal::MAX.checked_mul(d("1")), Some(Decimal::MAX));
    assert_eq!(Decimal::MAX.checked_mul(d("2")), None);
}

#[test]
fn a_product_past_28_places_rounds_half_to_even() {
    let tiny = d("1.0000000000000000000000000001");
    // 0.50000000000000000000000000005: a tie, next to an even digit.
    assert_eq!((tiny * d("0.5")).to_string(), "0.5000000000000000000000000000");
    // 1.50000000000000000000000000015: a tie, next to an odd digit.
    assert_eq!((tiny * d("1.5")).to_string(), "1.5000000000000000000000000002");
    // Below and above half.
    assert_eq!((tiny * d("0.4")).to_string(), "0.4000000000000000000000000000");
    assert_eq!((tiny * d("0.6")).to_string(), "0.6000000000000000000000000001");
    // Negative ties round to even as positive ones do.
    assert_eq!((tiny * d("-1.5")).to_string(), "-1.5000000000000000000000000002");
    assert_eq!(
        (d("0.00000000000005") * d("0.000000000000001")).to_string(),
        "0.0000000000000000000000000000"
    );
    assert_eq!(
        (d("0.00000000000015") * d("0.000000000000001")).to_string(),
        "0.0000000000000000000000000002"
    );
}

#[test]
fn a_product_whose_digits_would_not_fit_keeps_fewer_places() {
    // Ten at 14 places times one at 14 places is ten at 28, which needs
    // 10^29, past 96 bits; at 27 places it is 10^28.
    let product = d("10.00000000000000") * d("1.00000000000000");
    assert_eq!(product.to_string(), "10.000000000000000000000000000");
    assert_eq!(product, d("10"));
    assert_eq!(
        (d("7.0000000000000000000000000000") * d("1.1")).to_string(),
        "7.7000000000000000000000000000"
    );
    assert_eq!(
        (d("7.0000000000000000000000000000") * d("10")).to_string(),
        "70.000000000000000000000000000"
    );
}

#[test]
fn a_quotient_rounds_half_to_even_to_the_places_asked() {
    assert_eq!(d("1").divide(d("3"), 4).unwrap().to_string(), "0.3333");
    assert_eq!(d("2").divide(d("3"), 4).unwrap().to_string(), "0.6667");
    assert_eq!(d("-1").divide(d("3"), 4).unwrap().to_string(), "-0.3333");
    assert_eq!(d("1").divide(d("-3"), 4).unwrap().to_string(), "-0.3333");
    assert_eq!(d("10").divide(d("4"), 2).unwrap().to_string(), "2.50");
    assert_eq!(d("1").divide(d("8"), 2).unwrap().to_string(), "0.12");
    assert_eq!(d("3").divide(d("8"), 2).unwrap().to_string(), "0.38");
    assert_eq!(d("-1").divide(d("8"), 2).unwrap().to_string(), "-0.12");
    assert_eq!(d("0").divide(d("5"), 2).unwrap().to_string(), "0.00");
}

#[test]
fn a_quotient_reads_the_scales_of_both_sides() {
    assert_eq!(d("12.50").divide(d("0.5"), 1).unwrap().to_string(), "25.0");
    assert_eq!(d("1.5").divide(d("0.25"), 0).unwrap().to_string(), "6");
    assert_eq!(d("0.0001").divide(d("2"), 2).unwrap().to_string(), "0.00");
    assert_eq!(d("0.0001").divide(d("2"), 5).unwrap().to_string(), "0.00005");
}

#[test]
fn a_quotient_is_none_for_zero_for_too_many_places_and_for_an_overflow() {
    assert_eq!(d("1").divide(d("0"), 2), None);
    assert_eq!(d("1").divide(d("0.00"), 2), None);
    assert_eq!(d("1").divide(d("3"), 29), None);
    assert_eq!(d("1").divide(d("3"), 28).unwrap().to_string(), "0.3333333333333333333333333333");
    assert_eq!(d("7").divide(d("1"), 28).unwrap().to_string(), "7.0000000000000000000000000000");
    assert_eq!(d("8").divide(d("1"), 28), None);
    assert_eq!(Decimal::MAX.divide(d("0.1"), 0), None);
    assert_eq!(Decimal::MAX.divide(d("0.0000000000000000000000000001"), 28), None);
}

#[test]
fn rounding_goes_to_the_even_neighbor_on_a_tie() {
    for (text, places, rounded) in [
        ("2.5", 0, "2"),
        ("3.5", 0, "4"),
        ("-2.5", 0, "-2"),
        ("-3.5", 0, "-4"),
        ("2.51", 0, "3"),
        ("2.49", 0, "2"),
        ("1.005", 2, "1.00"),
        ("1.015", 2, "1.02"),
        ("0.0000000000000000000000000015", 27, "0.000000000000000000000000002"),
        ("79228162514264337593543950335", 0, "79228162514264337593543950335"),
        ("7.9228162514264337593543950335", 27, "7.922816251426433759354395034"),
    ] {
        assert_eq!(d(text).round(places).to_string(), rounded, "{text} to {places}");
    }
}

#[test]
fn rounding_to_more_places_than_it_has_changes_nothing() {
    assert_eq!(d("1.50").round(5).to_string(), "1.50");
    assert_eq!(d("1.50").round(2).to_string(), "1.50");
    assert_eq!(d("1.50").round(u32::MAX).to_string(), "1.50");
}

#[test]
fn a_float_is_the_nearest_to_the_number() {
    assert_eq!(d("0.1").to_f64().to_bits(), 0.1_f64.to_bits());
    assert_eq!(d("12.50").to_f64().to_bits(), 12.5_f64.to_bits());
    assert_eq!(d("-3").to_f64().to_bits(), (-3.0_f64).to_bits());
    assert_eq!(d("0.0000000000000000000000000001").to_f64().to_bits(), 1e-28_f64.to_bits());
    assert_eq!(
        Decimal::MAX.to_f64().to_bits(),
        79_228_162_514_264_337_593_543_950_335_f64.to_bits()
    );
    assert_eq!(d("0.00").to_f64().to_bits(), 0.0_f64.to_bits());
}

#[test]
fn a_float_never_goes_back_into_the_text() {
    // 0.1 + 0.2 is 0.30000000000000004 as floats; as decimals it is 0.3.
    assert_eq!((d("0.1") + d("0.2")).to_string(), "0.3");
    assert_ne!(0.1_f64 + 0.2_f64, 0.3_f64);
}

#[test]
fn integers_of_up_to_64_bits_convert_exactly() {
    assert_eq!(Decimal::from(u64::MAX).to_string(), "18446744073709551615");
    assert_eq!(Decimal::from(i64::MIN).to_string(), "-9223372036854775808");
    assert_eq!(Decimal::from(i64::MAX).to_string(), "9223372036854775807");
    assert_eq!(Decimal::from(-1_i8).to_string(), "-1");
    assert_eq!(Decimal::from(255_u8).to_string(), "255");
    assert_eq!(Decimal::from(-300_i16).to_string(), "-300");
    assert_eq!(Decimal::from(65_535_u16).to_string(), "65535");
    assert_eq!(Decimal::from(i32::MIN).to_string(), "-2147483648");
    assert_eq!(Decimal::from(u32::MAX).to_string(), "4294967295");
}

#[test]
fn a_text_reads_through_from_str() {
    assert_eq!("12.50".parse::<Decimal>(), Ok(d("12.50")));
    assert_eq!("12,50".parse::<Decimal>(), Err(ParseDecimalError));
    assert_eq!(
        ParseDecimalError.to_string(),
        "not a decimal number with at most 28 places and 96 bits of digits"
    );
}

#[test]
fn a_decimal_travels_as_its_text() {
    let value = toml::Value::try_from(d("12.50")).unwrap();
    assert_eq!(value, toml::Value::String("12.50".into()));
    let back: Decimal = toml::Value::String("12.50".into()).try_into().unwrap();
    assert_eq!(back.to_string(), "12.50");
    let negative: Decimal = toml::Value::String("-0.001".into()).try_into().unwrap();
    assert_eq!(negative.to_string(), "-0.001");
}

#[test]
fn a_decimal_is_not_read_from_what_is_not_its_text() {
    let refused = |value: toml::Value| value.try_into::<Decimal>().unwrap_err().to_string();
    assert!(refused(toml::Value::String("12,50".into())).contains("a decimal number as text"));
    assert!(
        refused(toml::Value::String("0.00000000000000000000000000001".into()))
            .contains("a decimal number as text")
    );
    assert!(refused(toml::Value::Integer(5)).contains("a decimal number as text"));
}

#[test]
fn a_decimal_is_a_command_argument_named_decimal() {
    fn is_command_arg<T: CommandArg>() {}
    is_command_arg::<Decimal>();
    assert_eq!(Decimal::folder_type(&mut Types::default()), TypeRef::Builtin("decimal"));
}

#[test]
fn a_field_of_decimals_reads_plain_text_and_steps_without_overflowing() {
    assert_eq!(<Decimal as Number>::parse_plain("-12.5"), Some(d("-12.5")));
    assert_eq!(<Decimal as Number>::parse_plain("12,5"), None);
    assert_eq!(d("1.25").step_by(d("0.25"), true).to_string(), "1.50");
    assert_eq!(d("1.25").step_by(d("0.25"), false).to_string(), "1.00");
    assert_eq!(Decimal::MAX.step_by(d("1"), true), Decimal::MAX);
    assert_eq!(Decimal::MIN.step_by(d("1"), false), Decimal::MIN);
    assert_eq!(Decimal::MIN.step_by(d("-1"), true), Decimal::MIN);
    assert_eq!(Decimal::MAX.step_by(d("-1"), false), Decimal::MAX);
    assert_eq!(<Decimal as Number>::unit(3).to_string(), "0.001");
    assert_eq!(<Decimal as Number>::unit(0).to_string(), "1");
    assert_eq!(<Decimal as Number>::unit(40).to_string(), "0.0000000000000000000000000001");
    assert_eq!(d("2.5").as_f64().to_bits(), 2.5_f64.to_bits());
}
