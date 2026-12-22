// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader of the value encoding. It reads bytes from outside the app,
//! so it takes nothing on trust:
//!
//! - it takes only the one encoding a value has, so that equal bytes and
//!   equal values stay the same question: an integer in a longer form, a
//!   half float, keys out of order and an array of unknown length are
//!   refused;
//! - it never asks for memory on the word of a length, follows a value only
//!   so deep, and makes only so many items of it.
//!
//! A newer writer is understood as section 40.3 of the design says: a field
//! the type does not know is skipped, and one it knows and the writer did
//! not is its default (0, false, an empty text or list, no option, and a
//! record of those). An ID, a variant, a date and a text that is parsed, such
//! as a color, have no default, so without one the value is refused. A tag of DukUI's first range is skipped, and one
//! of its second names the version it needs.

use std::fmt;

use serde::de::value::BorrowedStrDeserializer;
use serde::de::{
    self, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde::forward_to_deserialize_any;

use super::write::{major, simple};
use super::{DEEPEST, LONGEST, MOST_ITEMS, tag};

/// Why bytes are not the encoding of a value of the type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// They end before the value does.
    CutShort,
    /// The value ends before they do.
    Trailing,
    /// They hold a value in a form that the encoding does not have, such as
    /// an integer in more bytes than it takes. It says which.
    NotTheEncoding(&'static str),
    /// They hold a value of another type than the one asked for.
    Expected(&'static str),
    /// A field that has no default is not there.
    Missing(&'static str),
    /// They nest deeper than a value does.
    TooDeep,
    /// They are longer than a value is.
    TooLong,
    /// They hold something that only this version of DukUI, or a later one,
    /// reads.
    Needs {
        /// Its major version.
        major: u8,
        /// Its minor version.
        minor: u8,
    },
    /// The type refuses the value, or knows no variant of the name.
    Other(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::CutShort => f.write_str("the value is cut short"),
            DecodeError::Trailing => f.write_str("there is more after the value"),
            DecodeError::NotTheEncoding(what) => write!(f, "the encoding has no {what}"),
            DecodeError::Expected(what) => write!(f, "expected {what}"),
            DecodeError::Missing(field) => write!(f, "`{field}` is missing"),
            DecodeError::TooDeep => f.write_str("the value nests too deep"),
            DecodeError::TooLong => f.write_str("the value is too long"),
            DecodeError::Needs { major, minor } => {
                write!(f, "the value needs DukUI {major}.{minor} or later")
            }
            DecodeError::Other(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for DecodeError {}

impl de::Error for DecodeError {
    fn custom<T: fmt::Display>(why: T) -> DecodeError {
        DecodeError::Other(why.to_string())
    }

    fn missing_field(field: &'static str) -> DecodeError {
        DecodeError::Missing(field)
    }
}

/// What `take` reads of `bytes`, which it reads to their end.
pub(crate) fn read_with<'de, T>(
    bytes: &'de [u8],
    take: impl FnOnce(&mut Reader<'de>) -> Result<T, DecodeError>,
) -> Result<T, DecodeError> {
    if bytes.len() > LONGEST {
        return Err(DecodeError::TooLong);
    }
    let mut reader = Reader { rest: bytes, room: MOST_ITEMS, depth: 0 };
    let value = take(&mut reader)?;
    if reader.rest.is_empty() { Ok(value) } else { Err(DecodeError::Trailing) }
}

/// Reads values off the front of `rest`.
#[derive(Debug)]
pub(crate) struct Reader<'de> {
    rest: &'de [u8],
    /// How many more items and absent fields the value can have.
    room: usize,
    /// How many arrays and maps it stands in.
    depth: u8,
}

/// The head of an item.
#[derive(Clone, Copy, Debug)]
struct Head {
    major: u8,
    /// Its low five bits, which for major type 7 say what the value is.
    form: u8,
    /// The number it carries: an integer, a length, a tag, or a float's
    /// bits.
    count: u64,
}

impl<'de> Reader<'de> {
    fn take(&mut self, length: u64) -> Result<&'de [u8], DecodeError> {
        let length = usize::try_from(length).map_err(|_| DecodeError::CutShort)?;
        let (taken, rest) = self.rest.split_at_checked(length).ok_or(DecodeError::CutShort)?;
        self.rest = rest;
        Ok(taken)
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (taken, rest) = self.rest.split_first_chunk().ok_or(DecodeError::CutShort)?;
        self.rest = rest;
        Ok(*taken)
    }

    /// The next head, whatever it is.
    fn raw_head(&mut self) -> Result<Head, DecodeError> {
        let [first] = self.bytes()?;
        let (major, form) = (first >> 5, first & 0x1f);
        let (count, least) = match form {
            0..24 => (u64::from(form), 0),
            24 => (u64::from(u8::from_be_bytes(self.bytes()?)), 24),
            25 => (u64::from(u16::from_be_bytes(self.bytes()?)), 1 << 8),
            26 => (u64::from(u32::from_be_bytes(self.bytes()?)), 1 << 16),
            27 => (u64::from_be_bytes(self.bytes()?), 1 << 32),
            31 => return Err(DecodeError::NotTheEncoding("length left open")),
            _ => return Err(DecodeError::NotTheEncoding("such first byte")),
        };
        // A float is as wide as its type, whatever its bits are.
        if major != major::SIMPLE && count < least {
            return Err(DecodeError::NotTheEncoding("number in a longer form than it needs"));
        }
        Ok(Head { major, form, count })
    }

    /// The next head after the tags that a reader who does not know them
    /// skips. It may be the tag of a bignum.
    fn head(&mut self) -> Result<Head, DecodeError> {
        loop {
            let head = self.raw_head()?;
            if head.major != major::TAG || [tag::BIG, tag::BIG_NEGATIVE].contains(&head.count) {
                return Ok(head);
            }
            if tag::NEEDS.contains(&head.count) {
                let [.., major, minor] = head.count.to_be_bytes();
                return Err(DecodeError::Needs { major, minor });
            }
            if !tag::SKIPPED.contains(&head.count) {
                return Err(DecodeError::NotTheEncoding("such tag"));
            }
        }
    }

    /// The next head without taking it.
    fn peek(&mut self) -> Result<Head, DecodeError> {
        let rest = self.rest;
        let head = self.head();
        self.rest = rest;
        head
    }

    fn text(&mut self) -> Result<&'de str, DecodeError> {
        let head = self.head()?;
        if head.major != major::TEXT {
            return Err(DecodeError::Expected("text"));
        }
        self.text_of(head.count)
    }

    fn text_of(&mut self, length: u64) -> Result<&'de str, DecodeError> {
        std::str::from_utf8(self.take(length)?)
            .map_err(|_| DecodeError::NotTheEncoding("text that is not UTF-8"))
    }

    /// The digits of a bignum, whose tag was taken: one that would have fit
    /// an integer has that form only.
    fn big(&mut self) -> Result<u128, DecodeError> {
        let head = self.raw_head()?;
        if head.major != major::BYTES {
            return Err(DecodeError::NotTheEncoding("large integer that is not bytes"));
        }
        let digits = self.take(head.count)?;
        if digits.len() <= size_of::<u64>() || digits[0] == 0 {
            return Err(DecodeError::NotTheEncoding("number in a longer form than it needs"));
        }
        let mut bytes = [0; size_of::<u128>()];
        let from = bytes
            .len()
            .checked_sub(digits.len())
            .ok_or(DecodeError::Expected("an integer of 128 bits at most"))?;
        bytes[from..].copy_from_slice(digits);
        Ok(u128::from_be_bytes(bytes))
    }

    /// Hands the integer of `head` to `visitor`.
    fn integer<V: Visitor<'de>>(
        &mut self,
        head: Head,
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        let (negative, magnitude) = match (head.major, head.count) {
            (major::UNSIGNED, count) => return visitor.visit_u64(count),
            (major::NEGATIVE, count) => (true, u128::from(count)),
            (major::TAG, big) => (big == tag::BIG_NEGATIVE, self.big()?),
            _ => return Err(DecodeError::Expected("an integer")),
        };
        if !negative {
            return visitor.visit_u128(magnitude);
        }
        // `-1 - magnitude`, which is its bits turned over.
        let value = i128::try_from(magnitude)
            .map(|magnitude| !magnitude)
            .map_err(|_| DecodeError::Expected("an integer of 128 bits at most"))?;
        match i64::try_from(value) {
            Ok(value) => visitor.visit_i64(value),
            Err(_) => visitor.visit_i128(value),
        }
    }

    /// Hands what `head`, of major type 7, stands for to `visitor`.
    fn simple<V: Visitor<'de>>(head: Head, visitor: V) -> Result<V::Value, DecodeError> {
        match (major::SIMPLE << 5) | head.form {
            simple::FALSE => visitor.visit_bool(false),
            simple::TRUE => visitor.visit_bool(true),
            simple::NULL => visitor.visit_none(),
            simple::F32 => {
                let bits = u32::try_from(head.count).unwrap_or_default();
                let value = f32::from_bits(bits);
                checked(f64::from(value))?;
                visitor.visit_f32(value)
            }
            simple::F64 => visitor.visit_f64(checked(f64::from_bits(head.count))?),
            _ => Err(DecodeError::NotTheEncoding("such value")),
        }
    }

    /// Goes into an array or a map.
    fn enter(&mut self) -> Result<(), DecodeError> {
        if self.depth == DEEPEST {
            return Err(DecodeError::TooDeep);
        }
        self.depth += 1;
        Ok(())
    }

    fn array<V: Visitor<'de>>(&mut self, length: u64, visitor: V) -> Result<V::Value, DecodeError> {
        self.enter()?;
        let mut items = Items { reader: self, left: length };
        let value = visitor.visit_seq(&mut items)?;
        if items.left != 0 {
            return Err(DecodeError::Expected("a shorter list"));
        }
        self.depth -= 1;
        Ok(value)
    }

    /// Reads the fields of a map of `length` entries, whose type knows
    /// `known`.
    fn map<V: Visitor<'de>>(
        &mut self,
        length: u64,
        known: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        self.enter()?;
        let mut unread = known.to_vec();
        unread.reverse();
        let mut fields = Fields { reader: self, left: length, last: &[], unread, missing: None };
        let value = visitor.visit_map(&mut fields)?;
        if fields.left != 0 {
            return Err(DecodeError::Expected("fewer fields"));
        }
        self.depth -= 1;
        Ok(value)
    }
}

/// `value`, when it is a float that the encoding has.
fn checked(value: f64) -> Result<f64, DecodeError> {
    if value.is_nan() {
        return Err(DecodeError::NotTheEncoding("NaN"));
    }
    if value == 0.0 && value.is_sign_negative() {
        return Err(DecodeError::NotTheEncoding("-0.0"));
    }
    Ok(value)
}

/// Declares `deserialize_*` methods that hand on an item whose head is of
/// the form `$head`, and refuse any other as not `$expected`.
macro_rules! of_form {
    ($($method:ident: $form:ident, $expected:literal;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
            let head = self.head()?;
            if (head.major << 5) | head.form != simple::$form {
                return Err(DecodeError::Expected($expected));
            }
            Reader::simple(head, visitor)
        }
    )*};
}

macro_rules! integers {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
            let head = self.head()?;
            self.integer(head, visitor)
        }
    )*};
}

macro_rules! texts {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
            visitor.visit_borrowed_str(self.text()?)
        }
    )*};
}

macro_rules! no_form {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, DecodeError> {
            Err(DecodeError::Other("the value encoding has no such type".to_owned()))
        }
    )*};
}

impl<'de> Deserializer<'de> for &mut Reader<'de> {
    type Error = DecodeError;

    fn is_human_readable(&self) -> bool {
        false
    }

    /// Reads whatever comes: only a field that the type does not know is
    /// read so.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        let head = self.head()?;
        match head.major {
            major::TEXT => visitor.visit_borrowed_str(self.text_of(head.count)?),
            major::BYTES => visitor.visit_borrowed_bytes(self.take(head.count)?),
            major::ARRAY => self.array(head.count, visitor),
            major::MAP => self.map(head.count, &[], visitor),
            major::SIMPLE => Reader::simple(head, visitor),
            _ => self.integer(head, visitor),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        self.deserialize_any(visitor)
    }

    of_form! {
        deserialize_f32: F32, "a 32-bit float";
        deserialize_f64: F64, "a 64-bit float";
    }

    integers! {
        deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_u128
    }

    texts! { deserialize_char deserialize_str deserialize_string deserialize_identifier }

    no_form! { deserialize_bytes deserialize_byte_buf deserialize_unit deserialize_map }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        let head = self.head()?;
        match (head.major << 5) | head.form {
            simple::TRUE | simple::FALSE => Reader::simple(head, visitor),
            _ => Err(DecodeError::Expected("true or false")),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        let head = self.peek()?;
        if (head.major << 5) | head.form == simple::NULL {
            self.head()?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _visitor: V,
    ) -> Result<V::Value, DecodeError> {
        Err(DecodeError::Other("the value encoding has no such type".to_owned()))
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        let head = self.head()?;
        if head.major != major::ARRAY {
            return Err(DecodeError::Expected("a list"));
        }
        self.array(head.count, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _length: usize,
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _length: usize,
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        let head = self.head()?;
        if head.major != major::MAP {
            return Err(DecodeError::Expected("a record"));
        }
        self.map(head.count, fields, visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        let head = self.head()?;
        match (head.major, head.count) {
            (major::TEXT, length) => {
                let variant = self.text_of(length)?;
                visitor.visit_enum(BorrowedStrDeserializer::new(variant))
            }
            (major::MAP, 1) => {
                self.enter()?;
                let value = visitor.visit_enum(Variant { reader: self })?;
                self.depth -= 1;
                Ok(value)
            }
            _ => Err(DecodeError::Expected("a variant")),
        }
    }
}

/// Takes the place of one item from `room`.
fn take_one(room: &mut usize) -> Result<(), DecodeError> {
    *room = room.checked_sub(1).ok_or(DecodeError::TooLong)?;
    Ok(())
}

/// The items of an array.
struct Items<'a, 'de> {
    reader: &'a mut Reader<'de>,
    left: u64,
}

impl<'de> SeqAccess<'de> for Items<'_, 'de> {
    type Error = DecodeError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, DecodeError> {
        let Some(left) = self.left.checked_sub(1) else { return Ok(None) };
        self.left = left;
        take_one(&mut self.reader.room)?;
        seed.deserialize(&mut *self.reader).map(Some)
    }
}

/// The fields of a map, and after them those the type knows that the map
/// does not hold, each with its default.
struct Fields<'a, 'de> {
    reader: &'a mut Reader<'de>,
    left: u64,
    /// The key before, as it is encoded: each key comes after the last, in
    /// the order of those bytes.
    last: &'de [u8],
    /// The fields of the type that were not read.
    unread: Vec<&'static str>,
    /// The field whose default comes next.
    missing: Option<&'static str>,
}

impl<'de> MapAccess<'de> for Fields<'_, 'de> {
    type Error = DecodeError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, DecodeError> {
        if let Some(left) = self.left.checked_sub(1) {
            self.left = left;
            let from = self.reader.rest;
            let name = self.reader.text()?;
            let key = &from[..from.len() - self.reader.rest.len()];
            if key <= self.last {
                return Err(DecodeError::NotTheEncoding("field out of order"));
            }
            self.last = key;
            self.unread.retain(|unread| *unread != name);
            return seed.deserialize(BorrowedStrDeserializer::new(name)).map(Some);
        }
        self.missing = self.unread.pop();
        match self.missing {
            Some(name) => seed.deserialize(BorrowedStrDeserializer::new(name)).map(Some),
            None => Ok(None),
        }
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<T::Value, DecodeError> {
        match self.missing {
            Some(field) => seed.deserialize(Absent::of(field, &mut self.reader.room)?),
            None => seed.deserialize(&mut *self.reader),
        }
    }
}

/// The one entry of a map that is a variant with fields.
struct Variant<'a, 'de> {
    reader: &'a mut Reader<'de>,
}

impl<'de> EnumAccess<'de> for Variant<'_, 'de> {
    type Error = DecodeError;
    type Variant = Self;

    fn variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<(T::Value, Self), DecodeError> {
        let name = self.reader.text()?;
        Ok((seed.deserialize(BorrowedStrDeserializer::new(name))?, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_, 'de> {
    type Error = DecodeError;

    fn unit_variant(self) -> Result<(), DecodeError> {
        Err(DecodeError::Expected("a variant without fields"))
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, DecodeError> {
        seed.deserialize(self.reader)
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        _length: usize,
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        self.reader.deserialize_seq(visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        self.reader.deserialize_struct("", fields, visitor)
    }
}

/// The value of `field`, which the writer did not know: the default of its
/// type, when it has one that is the same in every language.
struct Absent<'a> {
    field: &'static str,
    /// What [`Reader`] has left of it.
    room: &'a mut usize,
}

impl<'a> Absent<'a> {
    fn of(field: &'static str, room: &'a mut usize) -> Result<Absent<'a>, DecodeError> {
        take_one(room)?;
        Ok(Absent { field, room })
    }

    fn missing<T>(&self) -> Result<T, DecodeError> {
        Err(DecodeError::Missing(self.field))
    }
}

macro_rules! zero {
    ($($method:ident => $visit:ident;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
            visitor.$visit(Default::default())
        }
    )*};
}

impl<'de> Deserializer<'de> for Absent<'_> {
    type Error = DecodeError;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, DecodeError> {
        self.missing()
    }

    zero! {
        deserialize_bool => visit_bool;
        deserialize_i8 => visit_i8;
        deserialize_i16 => visit_i16;
        deserialize_i32 => visit_i32;
        deserialize_i64 => visit_i64;
        deserialize_i128 => visit_i128;
        deserialize_u8 => visit_u8;
        deserialize_u16 => visit_u16;
        deserialize_u32 => visit_u32;
        deserialize_u64 => visit_u64;
        deserialize_u128 => visit_u128;
        deserialize_f32 => visit_f32;
        deserialize_f64 => visit_f64;
        deserialize_string => visit_string;
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        visitor.visit_none()
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DecodeError> {
        self.deserialize_tuple(0, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        length: usize,
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        visitor.visit_seq(Parts { field: self.field, room: self.room, left: length })
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DecodeError> {
        self.deserialize_tuple(fields.len(), visitor)
    }

    // An ID, a variant, a date and a text that is parsed, such as a URL,
    // have no default. A text that is not parsed asks for a `String`.
    forward_to_deserialize_any! {
        char str bytes byte_buf unit unit_struct newtype_struct tuple_struct map enum
        identifier ignored_any
    }
}

/// The parts of an absent tuple or record, each absent as well.
struct Parts<'a> {
    field: &'static str,
    room: &'a mut usize,
    left: usize,
}

impl<'de> SeqAccess<'de> for Parts<'_> {
    type Error = DecodeError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, DecodeError> {
        let Some(left) = self.left.checked_sub(1) else { return Ok(None) };
        self.left = left;
        seed.deserialize(Absent::of(self.field, self.room)?).map(Some)
    }
}
