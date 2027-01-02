// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `value_command(value, make)`: the command a custom widget keeps for the
//! value it shows (section 22.3 of the design).
//!
//! A widget that takes a value is built by a function that gets the value
//! shown and a `make` from a value to the command that sets it, which the
//! app writes as a variant's name (`NoteCommand::Rate`). The widget keeps
//! `make(value)` and sends `command.with_value(new)` when the person
//! changes the value, as the catalog's sliders and switches do. By the
//! rule of section 10.1, `make` does no more than place its argument in
//! the command's value field, which a debug build checks here: it calls
//! `make` again with another value ([`Probe::other`]) and compares the
//! result with the kept command set to that value.
//!
//! Section 22.3 has the check wait for the first real change, with the
//! new value. `make` is borrowed for the view's call alone (it is not
//! `'static`, and the widget keeps only the command), so nothing is left
//! to call by then: the check runs here, when the view builds the element,
//! with a value of the probe's choosing. It runs in debug builds only.

use std::ops::RangeInclusive;
use std::time::Duration;

use crate::command::{Commands, SetsValue};
use crate::time::{Date, Time};

/// A value the debug check of [`value_command`] can find another of.
pub trait Probe: Clone + PartialEq {
    /// A value other than `self`, or none where there is not one the check
    /// can tell apart (a float too large to have a neighbor).
    fn other(&self) -> Option<Self>;
}

impl Probe for bool {
    fn other(&self) -> Option<bool> {
        Some(!*self)
    }
}

macro_rules! whole {
    ($($kind:ty),*) => {$(
        impl Probe for $kind {
            fn other(&self) -> Option<$kind> {
                self.checked_add(1).or_else(|| self.checked_sub(1))
            }
        }
    )*};
}

whole!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

// A NaN equals nothing, itself included, so the two commands made with
// it would differ whatever `make` does: its other value is a number.
macro_rules! fractional {
    ($($kind:ty),*) => {$(
        impl Probe for $kind {
            fn other(&self) -> Option<$kind> {
                if self.is_nan() {
                    return Some(0.0);
                }
                [*self + 1.0, *self - 1.0].into_iter().find(|other| other != self)
            }
        }
    )*};
}

fractional!(f32, f64);

impl Probe for Duration {
    fn other(&self) -> Option<Duration> {
        self.checked_add(Duration::from_secs(1))
            .or_else(|| self.checked_sub(Duration::from_secs(1)))
    }
}

impl Probe for Date {
    fn other(&self) -> Option<Date> {
        [self.plus_days(1), self.plus_days(-1)].into_iter().find(|other| other != self)
    }
}

impl Probe for Time {
    fn other(&self) -> Option<Time> {
        let hour = (self.hour() + 1) % 24;
        Some(Time::new(hour, self.minute()).with_second(self.second()))
    }
}

/// Another range with the same first value.
impl<T: Probe> Probe for RangeInclusive<T> {
    fn other(&self) -> Option<RangeInclusive<T>> {
        self.end().other().map(|end| self.start().clone()..=end)
    }
}

/// Moved by a logical pixel more.
impl Probe for crate::layout::Transform {
    fn other(&self) -> Option<crate::layout::Transform> {
        let x = self.offset.x.other()?;
        Some(crate::layout::Transform {
            offset: crate::layout::Vector::new(x, self.offset.y),
            ..*self
        })
    }
}

/// A logical pixel further on.
impl Probe for crate::layout::Rect {
    fn other(&self) -> Option<crate::layout::Rect> {
        let x = self.origin.x.other()?;
        let origin = crate::layout::Point::new(x, self.origin.y);
        Some(crate::layout::Rect::new(origin, self.size))
    }
}

/// The color opposite on a screen.
impl Probe for crate::style::Color {
    fn other(&self) -> Option<crate::style::Color> {
        let [red, green, blue] = self.srgb_channels();
        Some(crate::style::Color::srgb(1.0 - red, 1.0 - green, if blue < 0.5 { 1.0 } else { 0.0 }))
    }
}

impl Probe for String {
    fn other(&self) -> Option<String> {
        Some(format!("{self}\u{0}"))
    }
}

/// The command `make` gives for `value`, which a custom widget keeps and
/// sets with [`SetsValue::with_value`].
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[must_use]
pub fn value_command<G, V>(value: V, make: impl Fn(V) -> G) -> G
where
    G: Commands + SetsValue<V>,
    V: Probe,
{
    let other = value.other();
    let command = make(value);
    if let Some(other) = other {
        debug_assert!(
            command.clone().with_value(other.clone()) == make(other),
            "the `make` of the widget for {command:?} does more than place its argument in the \
             command's value field: it must make the same command for either value"
        );
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::tests::Cmd;

    #[test]
    fn the_kept_command_is_the_one_made_for_the_value() {
        assert_eq!(value_command(true, Cmd::Pin), Cmd::Pin(true));
    }

    #[test]
    fn another_value_is_found_for_each_type_the_check_covers() {
        assert_eq!(7_u8.other(), Some(8));
        assert_eq!(u8::MAX.other(), Some(254));
        assert_eq!(true.other(), Some(false));
        assert_eq!(1.5_f64.other(), Some(2.5));
        // One more or less than the largest float rounds back to it.
        assert_eq!(f64::MAX.other(), None);
        assert_eq!(f64::NAN.other(), Some(0.0));
        assert_eq!(f32::NAN.other(), Some(0.0));
        assert_eq!(usize::MAX.other(), Some(usize::MAX - 1));
        let date = Date::new(2026, 12, 31).unwrap();
        assert_eq!(date.other(), Date::new(2027, 1, 1));
        assert_eq!(Duration::ZERO.other(), Some(Duration::from_secs(1)));
        assert_ne!(String::new().other(), Some(String::new()));
    }

    /// A command whose value field is a float.
    #[derive(Clone, Debug, PartialEq)]
    struct Volume(f64);

    impl Commands for Volume {
        fn id(&self) -> &'static str {
            "player.volume"
        }

        fn attributes(&self) -> crate::Attributes {
            crate::Attributes::new()
        }
    }

    impl SetsValue<f64> for Volume {
        fn with_value(self, value: f64) -> Volume {
            Volume(value)
        }
    }

    #[test]
    fn a_value_that_is_not_a_number_does_not_blame_make() {
        assert!(value_command(f64::NAN, Volume).0.is_nan());
        assert_eq!(value_command(0.5, Volume), Volume(0.5));
    }

    #[test]
    #[should_panic(expected = "does more than place its argument")]
    fn a_make_that_does_more_than_place_the_value_is_found_in_a_debug_build() {
        // `make` turns the value around, which `with_value` does not.
        let _ = value_command(true, |value| Cmd::Pin(!value));
    }
}
