// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The values an item is placed at: numbers, days, moments, lengths of time
//! and categories (section 13.5 of the design).
//!
//! A chart counts in `f64`: days since 1970, seconds since 1970, seconds, or
//! a category's place among those of its lane. A value that goes back to the
//! app is always the item's own, never one made from that number.

use std::ops::{Range, RangeInclusive};
use std::time::Duration;

use crate::arg::Choices;
use crate::time::{Date, DateTime, steps};
use crate::{Decimal, Text};

/// What a scale counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Counts {
    /// Plain numbers.
    #[default]
    Numbers,
    /// Whole numbers, between which nothing is: files, people.
    Whole,
    /// Whole days since 1970 began.
    Days,
    /// Seconds since 1970 began.
    Moments,
    /// Seconds.
    Lengths,
    /// Places in the list of categories.
    Categories,
}

/// What tells a category from the others.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CategoryKey {
    /// Its place in the order of its type's choices.
    Choice(usize),
    /// Its words.
    Words(String),
}

/// A category: what tells it apart, and what it reads as.
#[derive(Clone, Debug, PartialEq)]
pub struct Category {
    pub key: CategoryKey,
    pub words: Text,
}

/// Marks a type whose values a chart can place an item at: the integers,
/// `f32`, `f64` and [`Decimal`], [`Date`], [`DateTime`], [`Duration`], and
/// for categories an enum that derives `CommandArg`, a `String`, a
/// `&'static str` or a [`Text`].
#[diagnostic::on_unimplemented(
    message = "a chart cannot place an item at a `{Self}`",
    note = "it takes numbers, `Date`, `DateTime`, `Duration`, text, and an enum of plain \
            variants with `#[derive(CommandArg)]`"
)]
pub trait Place: Clone + PartialEq + Send + Sync + 'static + sealed::Placed {}

pub mod sealed {
    use super::{Category, Counts};

    /// How a value is counted, which only the types of this module say.
    pub trait Placed: Sized {
        /// What its scale counts.
        #[doc(hidden)]
        const COUNTS: Counts;

        /// The number it stands for; not one for a category.
        #[doc(hidden)]
        fn number(&self) -> f64;

        /// The value at `number`, for a tick; none for a category.
        #[doc(hidden)]
        fn of_number(number: f64) -> Option<Self>;

        /// The category it is; none for what is counted.
        #[doc(hidden)]
        fn category(&self) -> Option<Category> {
            None
        }
    }
}
use sealed::Placed;

macro_rules! numbers {
    ($counts:ident: $($kind:ty),*) => {$(
        impl Place for $kind {}

        impl Placed for $kind {
            const COUNTS: Counts = Counts::$counts;

            fn number(&self) -> f64 {
                *self as f64
            }

            fn of_number(number: f64) -> Option<$kind> {
                Some(number as $kind)
            }
        }
    )*};
}

numbers!(Whole: i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);
numbers!(Numbers: f32, f64);

impl Place for Decimal {}

impl Placed for Decimal {
    const COUNTS: Counts = Counts::Numbers;

    fn number(&self) -> f64 {
        crate::number::Number::as_f64(*self)
    }

    fn of_number(number: f64) -> Option<Decimal> {
        <Decimal as crate::number::Number>::parse_plain(&format!("{number}"))
    }
}

impl Place for Date {}

impl Placed for Date {
    const COUNTS: Counts = Counts::Days;

    fn number(&self) -> f64 {
        self.day_number() as f64
    }

    fn of_number(number: f64) -> Option<Date> {
        Date::of_day_number(number.floor() as i64)
    }
}

impl Place for DateTime {}

impl Placed for DateTime {
    const COUNTS: Counts = Counts::Moments;

    fn number(&self) -> f64 {
        steps::seconds(*self)
    }

    fn of_number(number: f64) -> Option<DateTime> {
        steps::moment_at(number)
    }
}

impl Place for Duration {}

impl Placed for Duration {
    const COUNTS: Counts = Counts::Lengths;

    fn number(&self) -> f64 {
        self.as_secs_f64()
    }

    fn of_number(number: f64) -> Option<Duration> {
        Duration::try_from_secs_f64(number).ok()
    }
}

impl<T: Choices + Sync> Place for T {}

impl<T: Choices + Sync> Placed for T {
    const COUNTS: Counts = Counts::Categories;

    fn number(&self) -> f64 {
        f64::NAN
    }

    fn of_number(_number: f64) -> Option<T> {
        None
    }

    fn category(&self) -> Option<Category> {
        // Every variant is among all of them.
        let place = T::all().iter().position(|choice| choice == self)?;
        Some(Category { key: CategoryKey::Choice(place), words: self.label() })
    }
}

macro_rules! words {
    ($($kind:ty, $text:expr);* $(;)?) => {$(
        impl Place for $kind {}

        impl Placed for $kind {
            const COUNTS: Counts = Counts::Categories;

            fn number(&self) -> f64 {
                f64::NAN
            }

            fn of_number(_number: f64) -> Option<$kind> {
                None
            }

            fn category(&self) -> Option<Category> {
                let words: fn(&$kind) -> Text = $text;
                let words = words(self);
                Some(Category { key: CategoryKey::Words(words.in_english()), words })
            }
        }
    )*};
}

words! {
    String, |words| Text::from(words);
    &'static str, |words| Text::data(words);
    Text, Text::clone;
}

/// What an item gives for one of its two directions: a [`Place`], an
/// `Option` of one, where `None` is no reading, or a range of two.
#[diagnostic::on_unimplemented(
    message = "a chart cannot place an item at a `{Self}`",
    note = "it takes a number, a `Date`, `DateTime` or `Duration`, a category, an `Option` of \
            one, or a range of two"
)]
pub trait Placing: Send + Sync + 'static {
    /// The type of the place itself.
    type Place: Place;

    /// Where it begins, and where it ends when it is a range; none for no
    /// reading.
    #[doc(hidden)]
    fn span(self) -> Option<(Self::Place, Option<Self::Place>)>;
}

impl<P: Place> Placing for P {
    type Place = P;

    fn span(self) -> Option<(P, Option<P>)> {
        Some((self, None))
    }
}

impl<P: Placing> Placing for Option<P> {
    type Place = P::Place;

    fn span(self) -> Option<(P::Place, Option<P::Place>)> {
        self.and_then(Placing::span)
    }
}

impl<P: Place> Placing for Range<P> {
    type Place = P;

    fn span(self) -> Option<(P, Option<P>)> {
        Some((self.start, Some(self.end)))
    }
}

impl<P: Place> Placing for RangeInclusive<P> {
    type Place = P;

    fn span(self) -> Option<(P, Option<P>)> {
        let (start, end) = self.into_inner();
        Some((start, Some(end)))
    }
}
