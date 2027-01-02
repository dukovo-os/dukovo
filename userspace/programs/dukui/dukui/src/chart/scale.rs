// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scales, which say how far along an axis a value is, and the round
//! numbers they begin and end at (section 13.5 of the design).

use std::ops::RangeInclusive;

use super::place::{Category, Place};

/// Says what an axis runs from and to, in place of what the data has.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale(pub(super) Set);

/// What a [`Scale`] sets.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Set {
    /// From one value to another.
    Between(f64, f64),
    /// The same, with the same room for each power of ten.
    Log(f64, f64),
    /// These categories, in this order, whether the data has them or not.
    Categories(Vec<Category>),
}

impl Scale {
    /// Equal room for equal steps, from the start of `range` to its end:
    /// numbers, or [`Duration`](std::time::Duration)s.
    #[must_use]
    pub fn linear<P: Place>(range: RangeInclusive<P>) -> Scale {
        Scale(Set::Between(range.start().number(), range.end().number()))
    }

    /// Equal room for each time ten, from the start of `range`, which is over
    /// zero, to its end. What is zero or less has no place on it.
    #[must_use]
    pub fn log<P: Place>(range: RangeInclusive<P>) -> Scale {
        Scale(Set::Log(range.start().number(), range.end().number()))
    }

    /// Days or moments from the start of `range` to its end.
    #[must_use]
    pub fn time<P: Place>(range: RangeInclusive<P>) -> Scale {
        Scale::linear(range)
    }

    /// The categories of `order`, in that order, whether an item has them or
    /// not. What an item has beyond them comes after.
    #[must_use]
    pub fn categories<P: Place>(order: impl IntoIterator<Item = P>) -> Scale {
        Scale(Set::Categories(order.into_iter().filter_map(|place| place.category()).collect()))
    }
}

/// The values from one end of an axis to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Extent {
    pub(super) low: f64,
    pub(super) high: f64,
    /// Whether each power of ten has the same room.
    pub(super) log: bool,
    /// The round step that both ends are multiples of, where DukUI chose
    /// them: its ticks go by it, so that there is one at each end.
    pub(super) step: Option<f64>,
}

impl Extent {
    /// From `low` to `high`, with room about them when they are one value.
    pub(super) fn new(low: f64, high: f64) -> Extent {
        let (low, high) = if low <= high { (low, high) } else { (high, low) };
        // Not one of two ends that lie further apart than a number goes.
        if !(high - low).is_finite() {
            return Extent { low: 0.0, high: 1.0, log: false, step: None };
        }
        if low == high {
            let room = if low == 0.0 { 1.0 } else { low.abs() / 2.0 };
            return Extent { low: low - room, high: high + room, log: false, step: None };
        }
        Extent { low, high, log: false, step: None }
    }

    /// The same by powers of ten; as it is when it reaches zero.
    pub(super) fn by_powers(self) -> Extent {
        Extent { log: self.low > 0.0, ..self }
    }

    /// How far along `value` is, 0 at the low end and 1 at the high one; not
    /// a number where it has no place.
    pub(super) fn fraction(&self, value: f64) -> f64 {
        if self.log {
            if value <= 0.0 {
                return f64::NAN;
            }
            return (value / self.low).ln() / (self.high / self.low).ln();
        }
        (value - self.low) / (self.high - self.low)
    }

    /// The value `fraction` along.
    pub(super) fn value(&self, fraction: f64) -> f64 {
        if self.log {
            return self.low * (self.high / self.low).powf(fraction);
        }
        self.low + fraction * (self.high - self.low)
    }

    pub(super) fn width(&self) -> f64 {
        self.high - self.low
    }

    pub(super) fn contains(&self, value: f64) -> bool {
        (self.low..=self.high).contains(&value)
    }

    /// It between multiples of a round step, of which it has one more than
    /// `steps` at most. `round` gives the least round step that is no less
    /// than what it is asked for.
    pub(super) fn rounded(self, steps: usize, round: fn(f64) -> f64) -> Extent {
        let step = round(self.width() / steps.max(1) as f64);
        let low = (self.low / step + 1e-9).floor() * step;
        let high = (self.high / step - 1e-9).ceil() * step;
        // Values that lie closer than the step's own last place stay.
        if low >= high {
            return self;
        }
        Extent { low, high, log: false, step: Some(step) }
    }
}

/// The least round step for whole things, such as files and people, that is
/// no less than `least`.
pub(super) fn whole_step(least: f64) -> f64 {
    let step = round_step(least.max(1.0));
    if step == 2.5 { 5.0 } else { step }
}

/// The least of 1, 2, 2.5 and 5 times a power of ten that is no less than
/// `least`.
pub(super) fn round_step(least: f64) -> f64 {
    if !(least > 0.0 && least.is_finite()) {
        return 1.0;
    }
    let power = 10_f64.powf(least.log10().floor());
    [1.0, 2.0, 2.5, 5.0]
        .map(|times| times * power)
        .into_iter()
        .find(|step| *step >= least * (1.0 - 1e-9))
        .unwrap_or(10.0 * power)
}

#[cfg(test)]
mod tests {
    use super::{Extent, round_step, whole_step};

    #[test]
    fn a_step_is_1_2_2_and_a_half_or_5_times_a_power_of_ten() {
        for (least, step) in
            [(0.9, 1.0), (1.0, 1.0), (1.2, 2.0), (2.1, 2.5), (3.0, 5.0), (7.0, 10.0), (0.03, 0.05)]
        {
            assert!((round_step(least) - step).abs() < 1e-12, "{least}: {}", round_step(least));
        }
        assert_eq!(round_step(0.0), 1.0);
        assert_eq!(round_step(f64::NAN), 1.0);
    }

    #[test]
    fn a_scale_begins_and_ends_at_round_numbers_around_the_data() {
        let extent = Extent::new(0.0, 82.0).rounded(4, round_step);
        assert_eq!((extent.low, extent.high, extent.step), (0.0, 100.0, Some(25.0)));
        let extent = Extent::new(-3.0, 7.0).rounded(4, round_step);
        assert_eq!((extent.low, extent.high), (-5.0, 7.5));
        let extent = Extent::new(-3.0, 7.0).rounded(4, whole_step);
        assert_eq!((extent.low, extent.high), (-5.0, 10.0));
    }

    #[test]
    fn whole_things_are_counted_by_whole_steps() {
        for (least, step) in [(0.1, 1.0), (1.5, 2.0), (2.1, 5.0), (21.0, 25.0)] {
            assert_eq!(whole_step(least), step, "{least}");
        }
    }

    #[test]
    fn ends_too_far_apart_for_a_number_or_too_near_for_a_step_are_still_a_scale() {
        assert_eq!(Extent::new(-f64::MAX, f64::MAX), Extent::new(0.0, 1.0));
        let near = Extent::new(1e17, 1e17 + 16.0).rounded(4, round_step);
        assert!(near.low < near.high, "{near:?}");
    }

    #[test]
    fn a_value_goes_to_its_place_and_back() {
        for extent in [Extent::new(-3.0, 7.0), Extent::new(1.0, 1000.0).by_powers()] {
            for fraction in [0.0, 0.25, 1.0] {
                assert!((extent.fraction(extent.value(fraction)) - fraction).abs() < 1e-12);
            }
        }
        assert!(Extent::new(1.0, 10.0).by_powers().fraction(0.0).is_nan(), "zero has no power");
    }

    #[test]
    fn one_value_alone_stands_in_the_middle() {
        for value in [0.0, 5.0, -2.0] {
            assert_eq!(Extent::new(value, value).fraction(value), 0.5);
        }
        assert_eq!(Extent::new(f64::NAN, 1.0), Extent::new(0.0, 1.0));
    }
}
