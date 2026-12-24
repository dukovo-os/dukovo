// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Decimal`], DukUI's exact number for amounts of money (section 14.6 of
//! the design): a 96-bit magnitude, a sign and a scale of 0 to 28 places,
//! as .NET's `decimal` is. The arithmetic is here, on `u128` for what
//! fits and on [`Wide`] for what does not. A wrong result of a sum,
//! product or quotient shows as a mismatch in `tests/decimal.rs`, whose
//! property test checks them against `i128`.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Add, Mul, Sub};
use std::str::FromStr;

use serde::de::{self, Deserialize, Deserializer, Unexpected, Visitor};
use serde::{Serialize, Serializer};

use super::value::{Number, sealed};
use super::wide::Wide;

/// The most places a `Decimal` has.
const MAX_SCALE: u32 = 28;

/// One past the largest magnitude: 2^96.
const MAGNITUDE_LIMIT: u128 = 1 << 96;

/// Holds an exact decimal number: up to 96 bits of digits and 0 to 28 of them
/// after the point, so `12.50` keeps its two places and `0.1 + 0.2` is
/// `0.3`. Two values are equal when their numbers are (`1.50 == 1.5`),
/// and print with the places they were made with.
///
/// It is `Copy`, orders by value, and reads and prints as text, which is
/// also how it travels in JSON and in a command (`"12.50"`). There is no
/// `/`, since a quotient needs a number of places: see
/// [`divide`](Decimal::divide).
#[derive(Clone, Copy)]
pub struct Decimal {
    /// Never set for a zero, so there is no negative zero to compare.
    negative: bool,
    /// Below [`MAGNITUDE_LIMIT`].
    magnitude: u128,
    /// At most [`MAX_SCALE`].
    scale: u32,
}

/// Says that a text is not a [`Decimal`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseDecimalError;

impl Decimal {
    /// The largest value: 79,228,162,514,264,337,593,543,950,335.
    pub const MAX: Decimal = Decimal { negative: false, magnitude: MAGNITUDE_LIMIT - 1, scale: 0 };

    /// The smallest value, the negative of [`MAX`](Decimal::MAX).
    pub const MIN: Decimal = Decimal { negative: true, magnitude: MAGNITUDE_LIMIT - 1, scale: 0 };

    /// The number `mantissa` divided by ten to the power `scale`, so
    /// `Decimal::new(1250, 2)` is 12.50. `None` when the mantissa needs
    /// more than 96 bits or `scale` is past 28.
    #[must_use]
    pub fn new(mantissa: i128, scale: u32) -> Option<Decimal> {
        Decimal::from_parts(mantissa < 0, mantissa.unsigned_abs(), scale)
    }

    /// The number a text writes: optional `-`, ASCII digits and at most
    /// one `.`, with at least one digit, and the places it writes as its
    /// scale (`"12.50"` has two). `None` for anything else, for more than
    /// 28 places, and for a value of more than 96 bits.
    #[must_use]
    pub fn parse(text: &str) -> Option<Decimal> {
        let (negative, unsigned) = match text.strip_prefix('-') {
            Some(digits) => (true, digits),
            None => (false, text),
        };
        let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        if whole.is_empty() && fraction.is_empty() {
            return None;
        }
        let scale = u32::try_from(fraction.len()).ok().filter(|&places| places <= MAX_SCALE)?;
        let mut magnitude = 0_u128;
        for digit in whole.bytes().chain(fraction.bytes()) {
            if !digit.is_ascii_digit() {
                return None;
            }
            // The magnitude is below 2^96 here, so ten times it fits.
            magnitude = magnitude * 10 + u128::from(digit - b'0');
            if magnitude >= MAGNITUDE_LIMIT {
                return None;
            }
        }
        Decimal::from_parts(negative, magnitude, scale)
    }

    /// The sum, which keeps the larger of the two scales. `None` when it
    /// does not fit in 96 bits.
    #[must_use]
    pub fn checked_add(self, other: Decimal) -> Option<Decimal> {
        let scale = self.scale.max(other.scale);
        let (left, right) = (self.magnitude_at(scale), other.magnitude_at(scale));
        if self.negative == other.negative {
            return Decimal::from_wide(self.negative, left.checked_add(right)?, scale);
        }
        match left.cmp(&right) {
            Ordering::Less => Decimal::from_wide(other.negative, right.minus(left), scale),
            _ => Decimal::from_wide(self.negative, left.minus(right), scale),
        }
    }

    /// The difference, which keeps the larger of the two scales. `None`
    /// when it does not fit in 96 bits.
    #[must_use]
    pub fn checked_sub(self, other: Decimal) -> Option<Decimal> {
        self.checked_add(other.negated())
    }

    /// The product, whose scale is the sum of the two, rounded half to
    /// even to at most 28 places: `12.50 * 1.5` is `18.750`. A product
    /// whose digits would not fit in 96 bits at 28 places is rounded to
    /// fewer places instead. `None` when its whole part does not fit.
    #[must_use]
    pub fn checked_mul(self, other: Decimal) -> Option<Decimal> {
        let product =
            Wide::from_u128(self.magnitude).checked_mul(Wide::from_u128(other.magnitude))?;
        let scale = self.scale + other.scale;
        let negative = self.negative != other.negative;
        for dropped in scale.saturating_sub(MAX_SCALE)..=scale {
            let rounded = product.divide_rounded(Wide::pow10(dropped)?);
            if let Some(result) = Decimal::from_wide(negative, rounded, scale - dropped) {
                return Some(result);
            }
        }
        None
    }

    /// The quotient rounded half to even to `places`. `None` when `other`
    /// is zero, when `places` is past 28, or when the quotient does not fit
    /// in 96 bits.
    #[must_use]
    pub fn divide(self, other: Decimal, places: u32) -> Option<Decimal> {
        if other.magnitude == 0 || places > MAX_SCALE {
            return None;
        }
        // (a / 10^sa) / (b / 10^sb) * 10^places is a * 10^(sb + places) /
        // (b * 10^sa): one integer division, rounded once.
        let numerator_scale = other.scale + places;
        let (numerator, denominator) = if numerator_scale >= self.scale {
            let shift = Wide::pow10(numerator_scale - self.scale)?;
            (Wide::from_u128(self.magnitude).checked_mul(shift)?, Wide::from_u128(other.magnitude))
        } else {
            let shift = Wide::pow10(self.scale - numerator_scale)?;
            (Wide::from_u128(self.magnitude), Wide::from_u128(other.magnitude).checked_mul(shift)?)
        };
        let quotient = numerator.divide_rounded(denominator);
        Decimal::from_wide(self.negative != other.negative, quotient, places)
    }

    /// The number rounded half to even to `places`, which is the number
    /// itself when it has no more places than that.
    #[must_use]
    pub fn round(self, places: u32) -> Decimal {
        if places >= self.scale {
            return self;
        }
        let divisor = 10_u128.pow(self.scale - places);
        let (quotient, remainder) = (self.magnitude / divisor, self.magnitude % divisor);
        // The remainder is below 10^28, so doubling it cannot overflow.
        let magnitude = match (remainder * 2).cmp(&divisor) {
            Ordering::Greater => quotient + 1,
            Ordering::Equal if quotient % 2 == 1 => quotient + 1,
            _ => quotient,
        };
        Decimal { negative: self.negative && magnitude != 0, magnitude, scale: places }
    }

    /// The nearest `f64`, for a chart. Money is never computed from it.
    #[must_use]
    #[allow(clippy::missing_panics_doc, reason = "the text of a Decimal always parses as a float")]
    pub fn to_f64(self) -> f64 {
        // Rust's float parser rounds correctly, which dividing two floats
        // by hand does not.
        self.to_string().parse().expect("the text of a Decimal is a valid float")
    }

    fn from_parts(negative: bool, magnitude: u128, scale: u32) -> Option<Decimal> {
        (magnitude < MAGNITUDE_LIMIT && scale <= MAX_SCALE).then_some(Decimal {
            negative: negative && magnitude != 0,
            magnitude,
            scale,
        })
    }

    fn from_wide(negative: bool, magnitude: Wide, scale: u32) -> Option<Decimal> {
        Decimal::from_parts(negative, magnitude.to_u128()?, scale)
    }

    fn negated(self) -> Decimal {
        Decimal { negative: !self.negative && self.magnitude != 0, ..self }
    }

    /// The magnitude written with `scale` places, which is not below the
    /// number's own.
    fn magnitude_at(self, scale: u32) -> Wide {
        let shift = Wide::from_u128(10_u128.pow(scale - self.scale));
        Wide::from_u128(self.magnitude)
            .checked_mul(shift)
            .expect("96 bits times at most 10^28 fit 256 bits")
    }

    /// The same number without trailing zeros, which equal numbers share.
    fn normalized(self) -> Decimal {
        let (mut magnitude, mut scale) = (self.magnitude, self.scale);
        while scale > 0 && magnitude % 10 == 0 {
            magnitude /= 10;
            scale -= 1;
        }
        Decimal { magnitude, scale, ..self }
    }
}

impl fmt::Display for Decimal {
    /// The digits and the places, exactly: `12.50`, `-0.001`, `3`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let places = self.scale as usize;
        let digits = format!("{:0>width$}", self.magnitude, width = places + 1);
        let (whole, fraction) = digits.split_at(digits.len() - places);
        let unsigned = if places == 0 { whole.to_owned() } else { format!("{whole}.{fraction}") };
        f.pad_integral(!self.negative, "", &unsigned)
    }
}

impl fmt::Debug for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Decimal({self})")
    }
}

impl fmt::Display for ParseDecimalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a decimal number with at most 28 places and 96 bits of digits")
    }
}

impl std::error::Error for ParseDecimalError {}

impl FromStr for Decimal {
    type Err = ParseDecimalError;

    fn from_str(text: &str) -> Result<Decimal, ParseDecimalError> {
        Decimal::parse(text).ok_or(ParseDecimalError)
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Decimal) -> Ordering {
        if self.negative != other.negative {
            return if self.negative { Ordering::Less } else { Ordering::Greater };
        }
        let scale = self.scale.max(other.scale);
        let by_magnitude = self.magnitude_at(scale).cmp(&other.magnitude_at(scale));
        if self.negative { by_magnitude.reverse() } else { by_magnitude }
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Decimal) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Decimal) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Decimal {}

impl Hash for Decimal {
    /// Equal numbers hash alike whatever their scales: `1.50` and `1.5`.
    fn hash<H: Hasher>(&self, state: &mut H) {
        let normal = self.normalized();
        (normal.negative, normal.magnitude, normal.scale).hash(state);
    }
}

macro_rules! from_unsigned {
    ($($kind:ty),*) => {$(
        impl From<$kind> for Decimal {
            fn from(value: $kind) -> Decimal {
                Decimal { negative: false, magnitude: u128::from(value), scale: 0 }
            }
        }
    )*};
}

macro_rules! from_signed {
    ($($kind:ty),*) => {$(
        impl From<$kind> for Decimal {
            fn from(value: $kind) -> Decimal {
                Decimal {
                    negative: value < 0,
                    magnitude: u128::from(value.unsigned_abs()),
                    scale: 0,
                }
            }
        }
    )*};
}

from_unsigned!(u8, u16, u32, u64);
from_signed!(i8, i16, i32, i64);

/// The operators panic where the `checked_` methods give `None`, in every
/// build, as integer arithmetic does in a debug build.
macro_rules! operator {
    ($trait:ident, $method:ident, $checked:ident, $verb:literal) => {
        impl $trait for Decimal {
            type Output = Decimal;

            #[doc = concat!("The ", $verb, " of two decimals; see [`Decimal::", stringify!($checked), "`].")]
            ///
            /// # Panics
            ///
            /// When the result does not fit in 96 bits.
            fn $method(self, other: Decimal) -> Decimal {
                self.$checked(other)
                    .unwrap_or_else(|| panic!("the {} of {self} and {other} overflows", $verb))
            }
        }
    };
}

operator!(Add, add, checked_add, "sum");
operator!(Sub, sub, checked_sub, "difference");
operator!(Mul, mul, checked_mul, "product");

impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Decimal, D::Error> {
        struct DecimalText;

        impl Visitor<'_> for DecimalText {
            type Value = Decimal;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a decimal number as text, such as \"12.50\"")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Decimal, E> {
                Decimal::parse(text).ok_or_else(|| E::invalid_value(Unexpected::Str(text), &self))
            }
        }

        deserializer.deserialize_str(DecimalText)
    }
}

impl sealed::Sealed for Decimal {}

impl Number for Decimal {
    fn parse_plain(text: &str) -> Option<Decimal> {
        Decimal::parse(text)
    }

    fn step_by(self, step: Decimal, up: bool) -> Decimal {
        let moved = if up { self.checked_add(step) } else { self.checked_sub(step) };
        // An overflow goes the way the step does, which a negative step
        // turns around.
        moved.unwrap_or(if up != step.negative { Decimal::MAX } else { Decimal::MIN })
    }

    fn as_f64(self) -> f64 {
        self.to_f64()
    }

    fn unit(places: u32) -> Decimal {
        Decimal { negative: false, magnitude: 1, scale: places.min(MAX_SCALE) }
    }
}

#[cfg(test)]
mod tests;
