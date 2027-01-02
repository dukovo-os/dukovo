// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Value`], for the built-in types. `#[derive(CommandArg)]` and
//! `#[derive(QueryValue)]` write it for an app's own.

use std::fmt;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::str::FromStr;
use std::time::Duration;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use jiff::SignedDuration;
use serde::de::{self, Deserialize, Deserializer, SeqAccess, Unexpected, Visitor};
use serde::ser::{Serialize, SerializeStruct, SerializeTuple, Serializer};

use crate::layout::Transform;
use crate::time::{Date, HourCycle, Time, TimeZone, Weekday};
use crate::widget::KeyCode;
use crate::{DateTime, Decimal, Keys, RelativePath, Url};

/// A type the commands folder can name, as it is written where it leaves
/// the app (section 27.5 of the design): every
/// [`CommandArg`](crate::CommandArg) and everything a query answers with.
///
/// The standard types have serde's traits already, but not with DukUI's
/// encoding, so a value goes through this trait, and [`Out`] and [`In`] hand
/// it to serde.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no form outside the app",
    note = "derive `CommandArg` on a value a command takes, or `QueryValue` on what a query \
            answers with"
)]
pub trait Value: Sized {
    /// Hands the value to `to`, in the form `to` is for.
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error>;

    /// Reads a value back from either form.
    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Self, D::Error>;

    /// Whether a number in it is NaN, which equals nothing, itself
    /// included, and so has no encoding: a command that carries one is
    /// refused.
    fn holds_nan(&self) -> bool {
        false
    }
}

/// A [`Value`] to serialize.
#[doc(hidden)]
pub struct Out<'a, T>(pub &'a T);

impl<T: Value> Serialize for Out<'_, T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.0.write(to)
    }
}

/// A [`Value`] that was deserialized.
#[doc(hidden)]
pub struct In<T>(pub T);

impl<'de, T: Value> Deserialize<'de> for In<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<In<T>, D::Error> {
        T::read(from).map(In)
    }
}

/// Reads the value inside the newtype `name`. A reader learns from it that
/// the value is of a type of its own, such as an ID, which has no default.
#[doc(hidden)]
pub fn read_newtype<'de, T: Value, D: Deserializer<'de>>(
    name: &'static str,
    from: D,
) -> Result<T, D::Error> {
    struct Inner<T>(PhantomData<T>);

    impl<'de, T: Value> Visitor<'de> for Inner<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(std::any::type_name::<T>())
        }

        fn visit_newtype_struct<D: Deserializer<'de>>(self, from: D) -> Result<T, D::Error> {
            T::read(from)
        }
    }

    from.deserialize_newtype_struct(name, Inner(PhantomData))
}

/// The types whose own serde implementation is DukUI's encoding.
macro_rules! by_serde {
    ($($kind:ty),* $(,)?) => {$(
        impl Value for $kind {
            fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                self.serialize(to)
            }

            fn read<'de, D: Deserializer<'de>>(from: D) -> Result<$kind, D::Error> {
                <$kind>::deserialize(from)
            }
        }
    )*};
}

by_serde! { bool, char, String }

/// The types that are their own serde implementation, and that a reader of
/// the form for people tells from text by a newtype of their folder name,
/// which JSON and TOML write as what is inside: a card writes a date in the
/// person's language, not as ISO 8601.
macro_rules! named_by_serde {
    ($($kind:ident => $name:literal),*) => {$(
        impl Value for $kind {
            fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                if to.is_human_readable() {
                    to.serialize_newtype_struct($name, self)
                } else {
                    self.serialize(to)
                }
            }

            fn read<'de, D: Deserializer<'de>>(from: D) -> Result<$kind, D::Error> {
                <$kind>::deserialize(from)
            }
        }
    )*};
}

named_by_serde!(Date => "date", Time => "time", DateTime => "date-time");

/// Reads a value from its text. DukUI's encoding has only the one text that
/// the type writes for a value, so there `#FFF` is no color and `.5` no
/// decimal number, though a person may write both.
struct Text<T> {
    expected: &'static str,
    only_one: bool,
    parse: fn(&str) -> Result<T, String>,
}

impl<T: fmt::Display> Visitor<'_> for Text<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.expected)
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<T, E> {
        let value = (self.parse)(text).map_err(E::custom)?;
        if self.only_one && value.to_string() != text {
            return Err(E::custom(format_args!("the encoding writes {text:?} as \"{value}\"")));
        }
        Ok(value)
    }
}

/// The types that are text in both forms, and parse it.
macro_rules! by_text {
    ($($kind:ty: $parse:expr, $expected:literal;)*) => {$(
        impl Value for $kind {
            fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.collect_str(self)
            }

            fn read<'de, D: Deserializer<'de>>(from: D) -> Result<$kind, D::Error> {
                let only_one = !from.is_human_readable();
                let parse = |text: &str| $parse(text).map_err(|why| why.to_string());
                from.deserialize_str(Text { expected: $expected, only_one, parse })
            }
        }
    )*};
}

by_text! {
    Decimal: Decimal::from_str, "a decimal number as text, such as \"12.50\"";
    Url: Url::parse, "the text of a web address";
    RelativePath: RelativePath::new, "the text of a path inside a folder";
    TimeZone: TimeZone::from_str, "the IANA name of a time zone, such as \"America/Denver\"";
    Weekday: Weekday::from_str, "the English name of a day of the week";
    HourCycle: HourCycle::from_str, "an hour cycle, \"H12\" or \"H23\"";
    KeyCode: KeyCode::from_str, "the web's name of a key, such as \"KeyW\"";
    // CSS Color 4, so that the color space travels with it.
    Color: Color::parse, "the text of a color, such as \"#1e90ff\"";
}

/// DukUI's own records of numbers, whose fields the commands folder does not
/// list, since every language has the type.
macro_rules! records {
    ($($kind:ident($name:literal) { $($field:ident: $read:ident<$ty:ty>),+ })*) => {$(
        impl Value for $kind {
            fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                let mut record = to.serialize_struct($name, [$(stringify!($field)),+].len())?;
                $(record.serialize_field(stringify!($field), &Out(&self.$field))?;)+
                record.end()
            }

            fn read<'de, D: Deserializer<'de>>(from: D) -> Result<$kind, D::Error> {
                #[derive(serde::Deserialize)]
                struct Read {
                    $($field: $read<$ty>),+
                }
                Read::deserialize(from).map(|read| $kind { $($field: read.$field.0),+ })
            }

            fn holds_nan(&self) -> bool {
                $(self.$field.holds_nan())||+
            }
        }
    )*};
}

records! {
    Point("point") { x: In<f64>, y: In<f64> }
    Vector("vector") { x: In<f64>, y: In<f64> }
    Size("size") { width: In<f64>, height: In<f64> }
    Rect("rect") { origin: In<Point>, size: Stated<Size> }
    Transform("transform") { offset: In<Vector>, scale: Stated<f64>, rotation: In<f64> }
}

/// A field that a reader does not give a default: a transform whose scale
/// were 0 would show nothing, and a rectangle with no size is none.
struct Stated<T>(T);

impl<'de, T: Value> Deserialize<'de> for Stated<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Stated<T>, D::Error> {
        read_newtype("stated", from).map(Stated)
    }
}

/// The newtype that the digits of a large integer are handed over in, in a
/// form for people. JSON writes what is in it. The encoder of stored files
/// tells the digits from text by its name, to see that they read back as an
/// integer.
pub(crate) const DIGITS: &str = "dukui::digits";

/// Reads an integer from any form of it: a number, decimal digits in a
/// string, or a float without a fraction, as JavaScript and JSON Schema
/// have `1.0` for the integer 1.
struct Integer<T> {
    /// The type's name, for an error.
    name: &'static str,
    kind: PhantomData<T>,
}

impl<T: TryFrom<i128> + TryFrom<u128> + std::str::FromStr> Visitor<'_> for Integer<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<T, E> {
        T::try_from(i128::from(value))
            .map_err(|_| E::invalid_value(Unexpected::Signed(value), &self))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<T, E> {
        T::try_from(u128::from(value))
            .map_err(|_| E::invalid_value(Unexpected::Unsigned(value), &self))
    }

    fn visit_i128<E: de::Error>(self, value: i128) -> Result<T, E> {
        T::try_from(value)
            .map_err(|_| E::invalid_value(Unexpected::Other("a large integer"), &self))
    }

    fn visit_u128<E: de::Error>(self, value: u128) -> Result<T, E> {
        T::try_from(value)
            .map_err(|_| E::invalid_value(Unexpected::Other("a large integer"), &self))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<T, E> {
        /// Below this a float holds every integer. The integer after it
        /// has no float, and is read as this one.
        const EXACT: f64 = 9_007_199_254_740_992.0;
        let whole = (value.fract() == 0.0 && value.abs() < EXACT).then(|| {
            #[expect(clippy::cast_possible_truncation, reason = "it is whole and within 2^53")]
            let whole = value as i64;
            T::try_from(i128::from(whole)).ok()
        });
        whole.flatten().ok_or_else(|| E::invalid_value(Unexpected::Float(value), &self))
    }

    fn visit_str<E: de::Error>(self, digits: &str) -> Result<T, E> {
        digits.parse().map_err(|_| E::invalid_value(Unexpected::Str(digits), &self))
    }
}

macro_rules! integers {
    ($($kind:ident: $write:ident, $read:ident, $digits:literal;)*) => {$(
        impl Value for $kind {
            fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                if $digits && to.is_human_readable() {
                    to.serialize_newtype_struct(DIGITS, &self.to_string())
                } else {
                    to.$write(*self)
                }
            }

            fn read<'de, D: Deserializer<'de>>(from: D) -> Result<$kind, D::Error> {
                let integer = Integer { name: stringify!($kind), kind: PhantomData };
                if from.is_human_readable() {
                    from.deserialize_any(integer)
                } else {
                    from.$read(integer)
                }
            }
        }
    )*};
}

integers! {
    i8: serialize_i8, deserialize_i8, false;
    i16: serialize_i16, deserialize_i16, false;
    i32: serialize_i32, deserialize_i32, false;
    i64: serialize_i64, deserialize_i64, true;
    i128: serialize_i128, deserialize_i128, true;
    u8: serialize_u8, deserialize_u8, false;
    u16: serialize_u16, deserialize_u16, false;
    u32: serialize_u32, deserialize_u32, false;
    u64: serialize_u64, deserialize_u64, true;
    u128: serialize_u128, deserialize_u128, true;
}

/// The text of a float that JSON has no number for, as JSON's protocol
/// buffers write it.
const NOT_FINITE: [(&str, f64); 3] =
    [("NaN", f64::NAN), ("Infinity", f64::INFINITY), ("-Infinity", f64::NEG_INFINITY)];

/// Hands `value` to `to`, a form for people: a number, or its name when it
/// is not finite.
fn write_float<S: Serializer>(value: f64, to: S) -> Result<S::Ok, S::Error> {
    if value.is_finite() {
        return to.serialize_f64(value);
    }
    to.serialize_str(match value {
        _ if value.is_nan() => "NaN",
        _ if value > 0.0 => "Infinity",
        _ => "-Infinity",
    })
}

/// Reads a float from a form for people, in which an integer is one too.
struct Float;

impl Visitor<'_> for Float {
    type Value = f64;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a number")
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<f64, E> {
        Ok(value)
    }

    #[expect(clippy::cast_precision_loss, reason = "a float is what the type holds")]
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<f64, E> {
        Ok(value as f64)
    }

    #[expect(clippy::cast_precision_loss, reason = "a float is what the type holds")]
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<f64, E> {
        Ok(value as f64)
    }

    fn visit_str<E: de::Error>(self, name: &str) -> Result<f64, E> {
        NOT_FINITE
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
            .ok_or_else(|| E::invalid_value(Unexpected::Str(name), &self))
    }
}

impl Value for f64 {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if to.is_human_readable() { write_float(*self, to) } else { to.serialize_f64(*self) }
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<f64, D::Error> {
        if from.is_human_readable() { from.deserialize_any(Float) } else { f64::deserialize(from) }
    }

    fn holds_nan(&self) -> bool {
        self.is_nan()
    }
}

impl Value for f32 {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if !to.is_human_readable() {
            return to.serialize_f32(*self);
        }
        // The `f64` a person would write for it: 0.1, and not the
        // 0.10000000149011612 that the `f32` is.
        let written = self.to_string().parse().unwrap_or_else(|_| f64::from(*self));
        write_float(written, to)
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<f32, D::Error> {
        if !from.is_human_readable() {
            return f32::deserialize(from);
        }
        let value = from.deserialize_any(Float)?;
        #[expect(clippy::cast_possible_truncation, reason = "the nearest `f32` is what it means")]
        let near = value as f32;
        if near.is_infinite() && value.is_finite() {
            return Err(de::Error::invalid_value(Unexpected::Float(value), &"f32"));
        }
        Ok(near)
    }

    fn holds_nan(&self) -> bool {
        self.is_nan()
    }
}

/// Written as ISO 8601 for people (`PT1M30S`), and as nanoseconds for DukUI.
impl Value for Duration {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if !to.is_human_readable() {
            return to.serialize_u128(self.as_nanos());
        }
        match SignedDuration::try_from(*self) {
            Ok(duration) => to.collect_str(&duration),
            Err(_) => Err(serde::ser::Error::custom("a duration too long for ISO 8601")),
        }
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Duration, D::Error> {
        const NANOS_IN_SECOND: u128 = 1_000_000_000;
        if from.is_human_readable() {
            let text = String::deserialize(from)?;
            let duration = text.parse::<SignedDuration>().map_err(de::Error::custom)?;
            return Duration::try_from(duration).map_err(de::Error::custom);
        }
        let nanos = u128::read(from)?;
        let seconds = u64::try_from(nanos / NANOS_IN_SECOND)
            .map_err(|_| de::Error::custom("a duration too long to hold"))?;
        let rest = u32::try_from(nanos % NANOS_IN_SECOND).unwrap_or_default();
        Ok(Duration::new(seconds, rest))
    }
}

impl<T: Value> Value for Option<T> {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match self {
            Some(value) => to.serialize_some(&Out(value)),
            None => to.serialize_none(),
        }
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Option<T>, D::Error> {
        Ok(Option::<In<T>>::deserialize(from)?.map(|In(value)| value))
    }

    fn holds_nan(&self) -> bool {
        self.as_ref().is_some_and(Value::holds_nan)
    }
}

impl<T: Value> Value for Vec<T> {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.iter().map(Out))
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<T>, D::Error> {
        struct Items<T>(PhantomData<T>);

        impl<'de, T: Value> Visitor<'de> for Items<T> {
            type Value = Vec<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut from: A) -> Result<Vec<T>, A::Error> {
                let mut items = Vec::new();
                while let Some(In(item)) = from.next_element()? {
                    items.push(item);
                }
                Ok(items)
            }
        }

        from.deserialize_seq(Items(PhantomData))
    }

    fn holds_nan(&self) -> bool {
        self.iter().any(Value::holds_nan)
    }
}

/// A key is `Eq`, so none is NaN and a long selection is not looked through.
impl<K: Value + Clone + Eq> Value for Keys<K> {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.into_iter().map(Out))
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Keys<K>, D::Error> {
        Vec::read(from).map(Keys::from)
    }
}

/// A range is its two ends, as a tuple of them is. One that ends before it
/// starts holds nothing, so a client that gives one is refused rather than
/// shown an empty chart or list.
impl<T: Value + PartialOrd> Value for RangeInclusive<T> {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut ends = to.serialize_tuple(2)?;
        ends.serialize_element(&Out(self.start()))?;
        ends.serialize_element(&Out(self.end()))?;
        ends.end()
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<RangeInclusive<T>, D::Error> {
        let (start, end) = <(T, T)>::read(from)?;
        if start > end {
            return Err(de::Error::custom("a range that ends before it starts"));
        }
        Ok(start..=end)
    }

    fn holds_nan(&self) -> bool {
        self.start().holds_nan() || self.end().holds_nan()
    }
}

macro_rules! tuple {
    ($count:literal: $($part:ident $at:tt),+) => {
        impl<$($part: Value),+> Value for ($($part,)+) {
            fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                let mut tuple = to.serialize_tuple($count)?;
                $(tuple.serialize_element(&Out(&self.$at))?;)+
                tuple.end()
            }

            fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                let read = <($(In<$part>,)+)>::deserialize(from)?;
                Ok(($(read.$at.0,)+))
            }

            fn holds_nan(&self) -> bool {
                $(self.$at.holds_nan())||+
            }
        }
    };
}

tuple!(2: T 0, U 1);
tuple!(3: T 0, U 1, V 2);
tuple!(4: T 0, U 1, V 2, W 3);
