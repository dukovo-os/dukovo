// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stored value read back from TOML: the deserializer of the forms
//! `encode.rs` writes. A 64- or 128-bit integer reads from a TOML integer
//! as well as from its digits, so that a file written by hand reads.

use std::fmt;
use std::str::FromStr;

use serde::de::value::{MapDeserializer, SeqDeserializer};
use serde::de::{self, DeserializeOwned, IntoDeserializer, Visitor};
use toml::Value;

use super::encode::NONE;

/// Why a stored value cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unread {
    /// A newer version of the app wrote it.
    Newer,
    /// It is not what the type holds, and why.
    Damaged(String),
}

/// What the message of an error says when it is [`Unread::Newer`]: serde
/// carries an error of a type's own as its text alone.
pub(super) const NEWER: &str = "a newer version of the app wrote it";

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unread::Newer => f.write_str(NEWER),
            Unread::Damaged(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Unread {}

impl de::Error for Unread {
    fn custom<T: fmt::Display>(message: T) -> Unread {
        let message = message.to_string();
        if message == NEWER { Unread::Newer } else { Unread::Damaged(message) }
    }
}

/// Reads a `T` from `value`.
pub(crate) fn read<T: DeserializeOwned>(value: Value) -> Result<T, Unread> {
    T::deserialize(Decoder(value))
}

/// Whether `value` is how `None` is written.
pub(super) fn is_none(value: &Value) -> bool {
    value.as_table().is_some_and(|table| {
        table.len() == 1 && table.get(NONE).is_some_and(|none| *none == Value::Boolean(true))
    })
}

pub(super) struct Decoder(pub(super) Value);

impl IntoDeserializer<'_, Unread> for Decoder {
    type Deserializer = Decoder;

    fn into_deserializer(self) -> Decoder {
        self
    }
}

impl Decoder {
    fn unexpected(&self, expected: &dyn de::Expected) -> Unread {
        let found = match &self.0 {
            Value::String(text) => de::Unexpected::Str(text),
            Value::Integer(number) => de::Unexpected::Signed(*number),
            Value::Float(number) => de::Unexpected::Float(*number),
            Value::Boolean(value) => de::Unexpected::Bool(*value),
            Value::Datetime(_) => de::Unexpected::Other("a date"),
            Value::Array(_) => de::Unexpected::Seq,
            Value::Table(_) => de::Unexpected::Map,
        };
        de::Error::invalid_type(found, expected)
    }

    /// The large integer the value holds, as digits or as an integer.
    fn wide<T: FromStr + TryFrom<i64>>(&self, expected: &dyn de::Expected) -> Result<T, Unread> {
        let number = match &self.0 {
            Value::String(digits) => digits.parse().ok(),
            Value::Integer(number) => T::try_from(*number).ok(),
            _ => None,
        };
        number.ok_or_else(|| self.unexpected(expected))
    }
}

impl<'de> de::Deserializer<'de> for Decoder {
    type Error = Unread;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        match self.0 {
            Value::String(text) => visitor.visit_string(text),
            Value::Integer(number) => visitor.visit_i64(number),
            Value::Float(number) => visitor.visit_f64(number),
            Value::Boolean(value) => visitor.visit_bool(value),
            Value::Datetime(date) => visitor.visit_string(date.to_string()),
            Value::Array(items) => {
                let mut items = SeqDeserializer::new(items.into_iter().map(Decoder));
                let read = visitor.visit_seq(&mut items)?;
                items.end()?;
                Ok(read)
            }
            Value::Table(entries) => {
                let entries = entries.into_iter().map(|(key, value)| (Key(key), Decoder(value)));
                let mut entries = MapDeserializer::new(entries);
                let read = visitor.visit_map(&mut entries)?;
                entries.end()?;
                Ok(read)
            }
        }
    }

    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        visitor.visit_i64(self.wide(&"a 64-bit integer or its digits")?)
    }

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        visitor.visit_i128(self.wide(&"a 128-bit integer or its digits")?)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        visitor.visit_u64(self.wide(&"a 64-bit integer of 0 or more, or its digits")?)
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        visitor.visit_u128(self.wide(&"a 128-bit integer of 0 or more, or its digits")?)
    }

    /// An integer is a float too: a person writes `scale = 2`.
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        match &self.0 {
            #[expect(clippy::cast_precision_loss, reason = "a float is asked for")]
            Value::Integer(number) => visitor.visit_f64(*number as f64),
            Value::Float(number) => visitor.visit_f64(*number),
            _ => Err(self.unexpected(&"a number")),
        }
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        self.deserialize_f64(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        if is_none(&self.0) { visitor.visit_none() } else { visitor.visit_some(self) }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        match &self.0 {
            Value::Table(_) => visitor.visit_unit(),
            _ => Err(self.unexpected(&visitor)),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Unread> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Unread> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Unread> {
        match self.0 {
            Value::String(variant) => visitor.visit_enum(Variant { name: variant, content: None }),
            Value::Table(table) if table.len() == 1 => {
                let Some((name, content)) = table.into_iter().next() else {
                    unreachable!("the table has one entry");
                };
                visitor.visit_enum(Variant { name, content: Some(content) })
            }
            other => Err(Decoder(other).unexpected(&"a variant's name, or a table of one variant")),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 u8 u16 u32 char str string bytes byte_buf seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

/// A variant's name with what it holds.
struct Variant {
    name: String,
    content: Option<Value>,
}

impl<'de> de::EnumAccess<'de> for Variant {
    type Error = Unread;
    type Variant = Content;

    fn variant_seed<S: de::DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Content), Unread> {
        Ok((seed.deserialize(Key(self.name))?, Content(self.content)))
    }
}

struct Content(Option<Value>);

impl Content {
    fn held(self, expected: &str) -> Result<Decoder, Unread> {
        self.0
            .map(Decoder)
            .ok_or_else(|| de::Error::invalid_type(de::Unexpected::UnitVariant, &expected))
    }
}

impl<'de> de::VariantAccess<'de> for Content {
    type Error = Unread;

    fn unit_variant(self) -> Result<(), Unread> {
        match self.0 {
            None => Ok(()),
            Some(content) => Err(Decoder(content).unexpected(&"a variant with no content")),
        }
    }

    fn newtype_variant_seed<S: de::DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<S::Value, Unread> {
        seed.deserialize(self.held("a variant with a value")?)
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        _length: usize,
        visitor: V,
    ) -> Result<V::Value, Unread> {
        de::Deserializer::deserialize_any(self.held("a variant with a list")?, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Unread> {
        de::Deserializer::deserialize_any(self.held("a variant with fields")?, visitor)
    }
}

/// A map's key, which is text whatever its type.
struct Key(String);

impl IntoDeserializer<'_, Unread> for Key {
    type Deserializer = Key;

    fn into_deserializer(self) -> Key {
        self
    }
}

macro_rules! parsed {
    ($($method:ident $visit:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
            match self.0.parse() {
                Ok(value) => visitor.$visit(value),
                Err(_) => {
                    Err(de::Error::invalid_value(de::Unexpected::Str(&self.0), &visitor))
                }
            }
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Key {
    type Error = Unread;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Unread> {
        visitor.visit_string(self.0)
    }

    parsed! {
        deserialize_bool visit_bool
        deserialize_i8 visit_i8
        deserialize_i16 visit_i16
        deserialize_i32 visit_i32
        deserialize_i64 visit_i64
        deserialize_i128 visit_i128
        deserialize_u8 visit_u8
        deserialize_u16 visit_u16
        deserialize_u32 visit_u32
        deserialize_u64 visit_u64
        deserialize_u128 visit_u128
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Unread> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Unread> {
        visitor.visit_enum(Variant { name: self.0, content: None })
    }

    serde::forward_to_deserialize_any! {
        f32 f64 char str string bytes byte_buf option unit unit_struct seq
        tuple tuple_struct map struct identifier ignored_any
    }
}
