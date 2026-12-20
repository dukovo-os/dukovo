// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`NumberFormat`]: how a number field shows its value, the range it
//! accepts and how far Up and Down move it (section 14.6 of the design).

use std::fmt;
use std::ops::RangeInclusive;

use super::{Currency, Number};
use crate::log;
use crate::{Reason, Text};

/// How a number is written for the person. The set grows with the units
/// of Phase 27, so a `match` on it has a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NumberStyle {
    /// A number with `places` digits after the point.
    Decimal {
        /// How many.
        places: u32,
    },
    /// An amount of money, with as many places as the currency's minor unit.
    Currency(Currency),
    /// A fraction as a percentage: 0.25 shows as 25 percent.
    Percent,
    /// A whole number.
    Integer,
}

/// What a number field shows and accepts: a style, and optionally the
/// range of values it takes and the step of Up and Down. `T` is the
/// field's own type, so an `f64` field's bounds are `f64`s and a
/// [`Decimal`](super::Decimal) field's are `Decimal`s:
///
/// ```
/// use dukui::{Currency, Decimal, NumberFormat};
///
/// let price = NumberFormat::currency(Currency::EUR)
///     .range(Decimal::from(0)..=Decimal::from(10_000));
/// assert!(price.check(Decimal::new(1250, 2).unwrap()).is_ok());
/// assert!(price.check(Decimal::from(10_001)).is_err());
/// ```
///
/// The places of a style say how a value is shown, not which values are
/// accepted: the field keeps what the person typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberFormat<T> {
    style: NumberStyle,
    bounds: Option<(T, T)>,
    step: Option<T>,
}

/// Why a number is not accepted. Each is one sentence for the person
/// (`Reason`), such as "Enter a number from 0 to 10,000."
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NumberError {
    /// The text is no number, or the value is a float that is not one.
    NotANumber,
    /// The value is outside the range, whose ends are given as numbers.
    Range {
        /// The smallest value accepted.
        min: f64,
        /// The largest value accepted.
        max: f64,
    },
    /// The value is outside the range of a percentage, whose ends are
    /// fractions: 0 and 1 are 0 and 100 percent.
    PercentRange {
        /// The smallest fraction accepted.
        min: f64,
        /// The largest fraction accepted.
        max: f64,
    },
}

impl Reason for NumberError {
    fn reason(&self) -> Text {
        match *self {
            NumberError::NotANumber => Text::message("dukui-number-not-a-number"),
            NumberError::Range { min, max } => {
                Text::message("dukui-number-range").arg("min", min).arg("max", max)
            }
            NumberError::PercentRange { min, max } => {
                Text::message("dukui-number-percent-range").arg("min", min).arg("max", max)
            }
        }
    }
}

impl fmt::Display for NumberError {
    /// The message's ID and arguments, for developers, as `#[derive(Reason)]`
    /// writes them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            NumberError::NotANumber => f.write_str("dukui-number-not-a-number"),
            NumberError::Range { min, max } => {
                write!(f, "dukui-number-range (min: {min}, max: {max})")
            }
            NumberError::PercentRange { min, max } => {
                write!(f, "dukui-number-percent-range (min: {min}, max: {max})")
            }
        }
    }
}

impl std::error::Error for NumberError {}

impl<T: Number> NumberFormat<T> {
    fn new(style: NumberStyle) -> NumberFormat<T> {
        NumberFormat { style, bounds: None, step: None }
    }

    /// Numbers with `places` digits after the point.
    #[must_use]
    pub fn decimal(places: u32) -> NumberFormat<T> {
        NumberFormat::new(NumberStyle::Decimal { places })
    }

    /// Amounts of money in `currency`, with the places of its minor unit.
    #[must_use]
    pub fn currency(currency: Currency) -> NumberFormat<T> {
        NumberFormat::new(NumberStyle::Currency(currency))
    }

    /// Fractions shown as percentages: the value 0.25 shows as 25 percent.
    #[must_use]
    pub fn percent() -> NumberFormat<T> {
        NumberFormat::new(NumberStyle::Percent)
    }

    /// Whole numbers, for an integer field.
    #[must_use]
    pub fn integer() -> NumberFormat<T> {
        NumberFormat::new(NumberStyle::Integer)
    }

    /// Accepts only values from the start of `range` to its end, both
    /// included.
    ///
    /// # Panics
    ///
    /// When the start is past the end, or either is not a number.
    #[must_use]
    pub fn range(mut self, range: RangeInclusive<T>) -> NumberFormat<T> {
        let (min, max) = range.into_inner();
        assert!(min <= max, "a number format's range must run from its smaller end to its larger");
        self.bounds = Some((min, max));
        self
    }

    /// Moves a value by `step` for each press of Up and Down: a positive
    /// amount of the field's own type. Without it, a step is one for an
    /// integer and one in the last place for a style with places.
    ///
    /// # Panics
    ///
    /// In a debug build, when `step` is zero, negative or not a number; a
    /// release build logs it and keeps the default step.
    #[must_use]
    pub fn step(mut self, step: T) -> NumberFormat<T> {
        if step.as_f64() > 0.0 {
            self.step = Some(step);
        } else {
            log::bug(format_args!(
                "a number format's step of {} is no length: it must be above zero",
                step.as_f64()
            ));
        }
        self
    }

    /// How values are written.
    #[must_use]
    pub fn style(&self) -> NumberStyle {
        self.style
    }

    /// The range of accepted values, if there is one.
    #[must_use]
    pub fn bounds(&self) -> Option<RangeInclusive<T>> {
        self.bounds.map(|(min, max)| min..=max)
    }

    /// How far Up and Down move a value.
    #[must_use]
    pub fn increment(&self) -> T {
        self.step.unwrap_or_else(|| T::unit(self.places()))
    }

    /// The value one press of Up, or of Down when `up` is false, gives: a
    /// step from `value`, kept inside the range.
    #[must_use]
    pub fn stepped(&self, value: T, up: bool) -> T {
        let moved = value.step_by(self.increment(), up);
        match self.bounds {
            Some((min, _)) if moved < min => min,
            Some((_, max)) if moved > max => max,
            _ => moved,
        }
    }

    /// Whether the field accepts `value`.
    ///
    /// # Errors
    ///
    /// [`NumberError::NotANumber`] for a float that is NaN, and the range's
    /// error for a value outside it.
    pub fn check(&self, value: T) -> Result<(), NumberError> {
        if value.partial_cmp(&value).is_none() {
            return Err(NumberError::NotANumber);
        }
        let Some((min, max)) = self.bounds else {
            return Ok(());
        };
        if (min..=max).contains(&value) {
            return Ok(());
        }
        let (min, max) = (min.as_f64(), max.as_f64());
        Err(match self.style {
            NumberStyle::Percent => NumberError::PercentRange { min, max },
            _ => NumberError::Range { min, max },
        })
    }

    /// The digits after the point a value is shown with.
    fn places(&self) -> u32 {
        match self.style {
            NumberStyle::Decimal { places } => places,
            // A currency without a minor unit is written like most: with two.
            NumberStyle::Currency(currency) => u32::from(currency.minor_unit_digits().unwrap_or(2)),
            // A percent is a hundredth of the fraction.
            NumberStyle::Percent => 2,
            NumberStyle::Integer => 0,
        }
    }
}

#[cfg(test)]
mod tests;
