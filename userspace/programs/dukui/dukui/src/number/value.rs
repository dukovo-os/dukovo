// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Number`], the types a number field edits: every integer type, `f64`
//! and [`Decimal`](super::Decimal) (section 14.6 of the design).

/// Keeps [`Number`] to the types DukUI implements it for.
pub(super) mod sealed {
    pub trait Sealed {}
}

/// Marks a type that a number field's value can have: an integer type, an
/// `f64`, or a [`Decimal`](super::Decimal). A [`NumberFormat`](super::NumberFormat)
/// is generic over it, so a field's bounds and step are of its own type.
pub trait Number: Copy + PartialOrd + sealed::Sealed {
    /// The value a text writes with ASCII digits, an optional leading `-`
    /// and, for a type with places, one `.`: what is left once the person's
    /// own separators and digits have been turned into these. `None` for
    /// anything else, for a value out of the type's range, and for a float
    /// too large to be finite.
    #[must_use]
    fn parse_plain(text: &str) -> Option<Self>;

    /// The value `step` above `self`, or below it when `up` is false,
    /// stopping at the largest or smallest value of the type instead of
    /// overflowing.
    #[must_use]
    fn step_by(self, step: Self, up: bool) -> Self;

    /// The value as a float, as a message shows it. An integer of more
    /// than 53 bits and a `Decimal` of more than 15 digits lose their
    /// last digits.
    #[must_use]
    fn as_f64(self) -> f64;

    /// The smallest step a value of `places` decimal places has: one for
    /// an integer type, whatever the places, and one in the last place for
    /// the other types.
    #[must_use]
    fn unit(places: u32) -> Self;
}

/// Whether `text` is an optional `-` and ASCII digits, with one `.` when
/// `fraction` allows it, and at least one digit.
fn is_plain(text: &str, fraction: bool) -> bool {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, places) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    (fraction || !unsigned.contains('.'))
        && !(whole.is_empty() && places.is_empty())
        && digits(whole)
        && digits(places)
}

macro_rules! integers {
    ($($kind:ty),*) => {$(
        impl sealed::Sealed for $kind {}

        impl Number for $kind {
            fn parse_plain(text: &str) -> Option<$kind> {
                if is_plain(text, false) { text.parse().ok() } else { None }
            }

            fn step_by(self, step: $kind, up: bool) -> $kind {
                if up { self.saturating_add(step) } else { self.saturating_sub(step) }
            }

            fn as_f64(self) -> f64 {
                // The loss of the last digits of a huge value is documented.
                self as f64
            }

            fn unit(_places: u32) -> $kind {
                1
            }
        }
    )*};
}

integers!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl sealed::Sealed for f64 {}

impl Number for f64 {
    fn parse_plain(text: &str) -> Option<f64> {
        if !is_plain(text, true) {
            return None;
        }
        // Adding zero turns -0.0 into 0.0: a person who typed "-0" typed zero.
        text.parse::<f64>().ok().filter(|value| value.is_finite()).map(|value| value + 0.0)
    }

    fn step_by(self, step: f64, up: bool) -> f64 {
        let moved = if up { self + step } else { self - step };
        // A sum past the largest float is infinity, which no field holds.
        moved.clamp(f64::MIN, f64::MAX)
    }

    fn as_f64(self) -> f64 {
        self
    }

    fn unit(places: u32) -> f64 {
        10_f64.powf(-f64::from(places))
    }
}

#[cfg(test)]
mod tests {
    use super::Number;

    #[test]
    fn an_integer_reads_digits_and_a_minus_sign_only() {
        assert_eq!(i32::parse_plain("-42"), Some(-42));
        assert_eq!(u8::parse_plain("007"), Some(7));
        assert_eq!(i64::parse_plain("0"), Some(0));
        for text in ["", "-", "+1", "1.5", "1.", ".5", "1,000", " 1", "1 ", "--1", "1-", "٣", "1e3"]
        {
            assert_eq!(i32::parse_plain(text), None, "{text:?}");
        }
    }

    #[test]
    fn an_integer_out_of_its_type_does_not_parse() {
        assert_eq!(u8::parse_plain("255"), Some(255));
        assert_eq!(u8::parse_plain("256"), None);
        assert_eq!(u8::parse_plain("-1"), None);
        assert_eq!(i8::parse_plain("-128"), Some(-128));
        assert_eq!(i8::parse_plain("-129"), None);
        assert_eq!(u128::parse_plain("340282366920938463463374607431768211455"), Some(u128::MAX));
        assert_eq!(i128::parse_plain("-170141183460469231731687303715884105728"), Some(i128::MIN));
    }

    #[test]
    fn a_float_reads_digits_a_minus_sign_and_one_point() {
        assert_eq!(f64::parse_plain("-12.5"), Some(-12.5));
        assert_eq!(f64::parse_plain(".5"), Some(0.5));
        assert_eq!(f64::parse_plain("5."), Some(5.0));
        assert_eq!(f64::parse_plain("0.1").map(f64::to_bits), Some(0.1_f64.to_bits()));
        for text in ["", "-", ".", "+1", "1,5", "1.2.3", "1e3", "NaN", "inf", "infinity", " 1"] {
            assert_eq!(f64::parse_plain(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_float_that_is_not_finite_does_not_parse() {
        assert_eq!(f64::parse_plain(&"9".repeat(400)), None);
    }

    #[test]
    fn negative_zero_reads_zero() {
        assert_eq!(f64::parse_plain("-0").map(f64::to_bits), Some(0.0_f64.to_bits()));
        assert_eq!(f64::parse_plain("-0.0").map(f64::to_bits), Some(0.0_f64.to_bits()));
        assert_eq!(i32::parse_plain("-0"), Some(0));
    }

    #[test]
    fn integers_step_and_stop_at_the_ends_of_their_type() {
        assert_eq!(5_i32.step_by(2, true), 7);
        assert_eq!(5_i32.step_by(2, false), 3);
        assert_eq!(254_u8.step_by(5, true), 255);
        assert_eq!(2_u8.step_by(5, false), 0);
        assert_eq!(i64::MIN.step_by(1, false), i64::MIN);
        assert_eq!(i128::MAX.step_by(1, true), i128::MAX);
    }

    #[test]
    fn floats_step_and_stop_short_of_infinity() {
        assert_eq!(1.5_f64.step_by(0.25, true), 1.75);
        assert_eq!(1.5_f64.step_by(0.25, false), 1.25);
        assert_eq!(f64::MAX.step_by(f64::MAX, true), f64::MAX);
        assert_eq!(f64::MIN.step_by(f64::MAX, false), f64::MIN);
        assert!(f64::NAN.step_by(1.0, true).is_nan());
    }

    #[test]
    fn the_smallest_step_is_one_in_the_last_place() {
        assert_eq!(u16::unit(2), 1);
        assert_eq!(i64::unit(0), 1);
        assert_eq!(f64::unit(0).to_bits(), 1.0_f64.to_bits());
        assert_eq!(f64::unit(2).to_bits(), 0.01_f64.to_bits());
    }

    #[test]
    fn a_value_is_a_float_for_a_message() {
        assert_eq!((-3_i8).as_f64().to_bits(), (-3.0_f64).to_bits());
        assert_eq!(u64::MAX.as_f64(), 18_446_744_073_709_551_616.0);
        assert_eq!(2.5_f64.as_f64().to_bits(), 2.5_f64.to_bits());
    }
}
