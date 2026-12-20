// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Decimal` as an app sees it (section 14.6 of the design): the examples
//! of the design, every boundary of its 96 bits and 28 places, and
//! properties against `i128` arithmetic, which holds the same numbers at a
//! fixed scale. The values of the properties are drawn from a seeded
//! generator, so a failure names the draw that fails again on every run.

#![forbid(unsafe_code)]

// The seeded generator of PR 2c, which draws the same on every machine.
#[path = "../src/rng.rs"]
mod rng;

use std::collections::{BTreeSet, HashSet};

use dukui::Decimal;
use rng::Rng;

fn d(text: &str) -> Decimal {
    Decimal::parse(text).unwrap_or_else(|| panic!("{text:?} is a decimal"))
}

#[test]
fn the_examples_of_the_design_hold() {
    assert_eq!(Decimal::new(1250, 2).unwrap().to_string(), "12.50");
    assert_eq!(Decimal::parse("12.50"), Decimal::new(1250, 2));
    assert_eq!((d("12.50") * d("1.5")).to_string(), "18.750");
    assert_eq!(Decimal::from(10_000_u32).to_string(), "10000");
    assert_eq!((d("0.1") + d("0.2")).to_string(), "0.3");
}

#[test]
fn a_decimal_fits_96_bits_and_28_places_and_no_more() {
    let largest = (1_i128 << 96) - 1;
    assert!(Decimal::new(largest, 0).is_some());
    assert!(Decimal::new(-largest, 28).is_some());
    assert_eq!(Decimal::new(largest + 1, 0), None);
    assert_eq!(Decimal::new(-largest - 1, 0), None);
    assert!(Decimal::new(1, 28).is_some());
    assert_eq!(Decimal::new(1, 29), None);
    assert_eq!(Decimal::new(0, 29), None);
}

#[test]
fn the_plain_operators_panic_on_overflow_in_every_build() {
    let largest = Decimal::new((1 << 96) - 1, 0).unwrap();
    let panics = |work: fn(Decimal, Decimal) -> Decimal, left, right| {
        std::panic::catch_unwind(|| work(left, right)).is_err()
    };
    assert!(panics(|a, b| a + b, largest, d("1")));
    assert!(panics(|a, b| a - b, d("-2"), largest));
    assert!(panics(|a, b| a * b, largest, d("2")));
    assert_eq!(largest.checked_add(d("1")), None);
    assert_eq!(largest.checked_sub(d("-1")), None);
    assert_eq!(largest.checked_mul(d("2")), None);
    assert!(!panics(|a, b| a + b, largest, d("0")));
}

#[test]
fn half_to_even_goes_down_to_an_even_digit_and_up_to_one() {
    assert_eq!(d("0.125").round(2).to_string(), "0.12");
    assert_eq!(d("0.135").round(2).to_string(), "0.14");
    assert_eq!(d("-0.125").round(2).to_string(), "-0.12");
    assert_eq!(d("-0.135").round(2).to_string(), "-0.14");
    assert_eq!(d("1").divide(d("8"), 2).unwrap().to_string(), "0.12");
    assert_eq!(d("3").divide(d("8"), 2).unwrap().to_string(), "0.38");
    let tiny = d("1.0000000000000000000000000001");
    assert_eq!((tiny * d("0.5")).to_string(), "0.5000000000000000000000000000");
    assert_eq!((tiny * d("1.5")).to_string(), "1.5000000000000000000000000002");
}

#[test]
fn negative_zero_reads_zero_in_every_way_to_make_one() {
    for zero in [d("-0"), d("-0.00"), Decimal::new(0, 2).unwrap(), d("-1") * d("0")] {
        assert!(!zero.to_string().starts_with('-'), "{zero}");
        assert_eq!(zero, d("0"));
    }
    assert_eq!(d("-0.4").round(0).to_string(), "0");
    assert_eq!(d("-0.0001").divide(d("1000"), 2).unwrap().to_string(), "0.00");
}

#[test]
fn equal_numbers_are_one_key_to_a_set_and_sort_by_value() {
    let set: HashSet<Decimal> = ["1.5", "1.50", "1.500", "2", "2.0", "-0"].map(d).into();
    assert_eq!(set.len(), 3);
    let ordered: BTreeSet<Decimal> = ["10", "9.99", "-3", "-3.0", "0"].map(d).into();
    assert_eq!(ordered.into_iter().collect::<Vec<_>>(), ["-3", "0", "9.99", "10"].map(d));
}

/// The magnitude every `Decimal` is below.
const LIMIT: i128 = 1 << 96;

/// How many draws each property makes.
const DRAWS: u64 = 20_000;

fn pow10(exponent: u32) -> i128 {
    10_i128.pow(exponent)
}

/// A value of up to `bits` bits with a random sign.
fn signed(rng: &mut Rng, bits: u32) -> i128 {
    let magnitude = i128::try_from(rng.next_u128() >> (128 - bits)).unwrap();
    if rng.next_u64() & 1 == 0 { magnitude } else { -magnitude }
}

/// A scale from 0 to 28, with the ends drawn more often than by chance.
fn draw_scale(rng: &mut Rng) -> u32 {
    match rng.next_u64() % 8 {
        0 => 0,
        1 => 28,
        _ => u32::try_from(rng.next_u64() % 29).unwrap(),
    }
}

/// `x / divisor` rounded to the nearest whole number, half to even.
fn divide_even(x: i128, divisor: i128) -> i128 {
    let (floor, remainder) = (x.div_euclid(divisor), x.rem_euclid(divisor));
    match (2 * remainder).cmp(&divisor) {
        std::cmp::Ordering::Greater => floor + 1,
        std::cmp::Ordering::Equal if floor % 2 != 0 => floor + 1,
        _ => floor,
    }
}

/// The text of `mantissa` at `scale` places, or `None` when it does not fit.
fn expected(mantissa: i128, scale: u32) -> Option<String> {
    Decimal::new(mantissa, scale).map(|value| value.to_string())
}

fn shown(value: Option<Decimal>) -> Option<String> {
    value.map(|value| value.to_string())
}

#[test]
fn sums_and_differences_at_a_fixed_scale_are_those_of_i128() {
    let mut rng = Rng::seeded(1);
    for draw in 0..DRAWS {
        let scale = draw_scale(&mut rng);
        let (x, y) = (signed(&mut rng, 95), signed(&mut rng, 95));
        let (a, b) = (Decimal::new(x, scale).unwrap(), Decimal::new(y, scale).unwrap());
        assert_eq!(shown(a.checked_add(b)), expected(x + y, scale), "draw {draw}: {a} + {b}");
        assert_eq!(shown(a.checked_sub(b)), expected(x - y, scale), "draw {draw}: {a} - {b}");
    }
}

#[test]
fn sums_and_order_across_scales_are_those_of_i128_at_the_larger_scale() {
    let mut rng = Rng::seeded(2);
    for draw in 0..DRAWS {
        let (left_scale, right_scale) = (draw_scale(&mut rng), draw_scale(&mut rng));
        let (x, y) = (signed(&mut rng, 30), signed(&mut rng, 30));
        let (a, b) = (Decimal::new(x, left_scale).unwrap(), Decimal::new(y, right_scale).unwrap());
        let common = left_scale.max(right_scale);
        let (aligned_x, aligned_y) =
            (x * pow10(common - left_scale), y * pow10(common - right_scale));
        assert_eq!(a.cmp(&b), aligned_x.cmp(&aligned_y), "draw {draw}: {a} against {b}");
        assert_eq!(a == b, aligned_x == aligned_y, "draw {draw}: {a} == {b}");
        assert_eq!(
            shown(a.checked_add(b)),
            expected(aligned_x + aligned_y, common),
            "draw {draw}: {a} + {b}"
        );
    }
}

/// The product of two decimals as the design gives it: the sum of the
/// scales, rounded half to even to at most 28 places, and to fewer where
/// the digits would not fit 96 bits.
fn expected_product(product: i128, scale: u32) -> Option<String> {
    (scale.saturating_sub(28)..=scale).find_map(|dropped| {
        // Past 10^38 the divisor does not fit an `i128`, and a product
        // of below 2^124 rounds to zero by then.
        let rounded =
            10_i128.checked_pow(dropped).map_or(0, |divisor| divide_even(product, divisor));
        expected(rounded, scale - dropped).filter(|_| rounded.abs() < LIMIT)
    })
}

#[test]
fn products_round_half_to_even_as_i128_does() {
    let mut rng = Rng::seeded(3);
    for draw in 0..DRAWS {
        let (left_scale, right_scale) = (draw_scale(&mut rng), draw_scale(&mut rng));
        let bits = [4, 20, 62][usize::try_from(rng.next_u64() % 3).unwrap()];
        let (x, y) = (signed(&mut rng, bits), signed(&mut rng, bits));
        let (a, b) = (Decimal::new(x, left_scale).unwrap(), Decimal::new(y, right_scale).unwrap());
        assert_eq!(
            shown(a.checked_mul(b)),
            expected_product(x * y, left_scale + right_scale),
            "draw {draw}: {a} * {b}"
        );
    }
}

#[test]
fn rounding_is_half_to_even_as_i128_does() {
    let mut rng = Rng::seeded(4);
    for draw in 0..DRAWS {
        let from = draw_scale(&mut rng);
        let places = u32::try_from(rng.next_u64() % 31).unwrap();
        let x = signed(&mut rng, 95);
        let value = Decimal::new(x, from).unwrap();
        let wanted = if places >= from {
            expected(x, from)
        } else {
            expected(divide_even(x, pow10(from - places)), places)
        };
        assert_eq!(
            Some(value.round(places).to_string()),
            wanted,
            "draw {draw}: {value} to {places}"
        );
    }
}

#[test]
fn quotients_round_half_to_even_as_i128_does() {
    let mut rng = Rng::seeded(5);
    for draw in 0..DRAWS {
        let (left_scale, right_scale) = (rng.next_u64() % 11, rng.next_u64() % 11);
        let (left_scale, right_scale) =
            (u32::try_from(left_scale).unwrap(), u32::try_from(right_scale).unwrap());
        let places = u32::try_from(rng.next_u64() % 11).unwrap();
        let (x, y) = (signed(&mut rng, 40), signed(&mut rng, 40));
        let (a, b) = (Decimal::new(x, left_scale).unwrap(), Decimal::new(y, right_scale).unwrap());
        // x / 10^sa over y / 10^sb, times 10^places, as one fraction.
        let (mut numerator, mut denominator) =
            (x * pow10(right_scale + places), y * pow10(left_scale));
        if denominator < 0 {
            (numerator, denominator) = (-numerator, -denominator);
        }
        let wanted =
            (y != 0).then(|| expected(divide_even(numerator, denominator), places)).flatten();
        assert_eq!(shown(a.divide(b, places)), wanted, "draw {draw}: {a} / {b} to {places}");
    }
}

#[test]
fn a_text_reads_back_as_the_number_it_came_from() {
    let mut rng = Rng::seeded(6);
    for draw in 0..DRAWS {
        let scale = draw_scale(&mut rng);
        let value = Decimal::new(signed(&mut rng, 96), scale).unwrap();
        let text = value.to_string();
        let back = Decimal::parse(&text).unwrap_or_else(|| panic!("draw {draw}: {text}"));
        assert_eq!(back, value, "draw {draw}");
        assert_eq!(back.to_string(), text, "draw {draw}");
    }
}

#[test]
fn a_float_is_the_nearest_to_a_number_that_floats_hold_exactly() {
    let mut rng = Rng::seeded(7);
    for draw in 0..DRAWS {
        // A mantissa of up to 53 bits and a power of ten up to 10^22 are
        // exact floats, so their quotient is the correctly rounded value.
        let places = u32::try_from(rng.next_u64() % 23).unwrap();
        let x = signed(&mut rng, 53);
        let value = Decimal::new(x, places).unwrap();
        let wanted = x as f64 / 10_f64.powi(i32::try_from(places).unwrap());
        assert_eq!(value.to_f64().to_bits(), wanted.to_bits(), "draw {draw}: {value}");
    }
}
