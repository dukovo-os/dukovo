// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The writer of the value encoding: deterministic CBOR (RFC 8949, section
//! 4.2), as the module above gives it. It is DukUI's own, since a library's
//! "canonical" mode differs from the next one's in the order of keys and in
//! the width of floats, and one value must have one encoding in every
//! language.

use std::fmt;

use serde::ser::{self, Serialize};

use super::{DEEPEST, LONGEST, MOST_ITEMS, tag};

/// Why a value has no encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EncodeError {
    /// A number in it is NaN, which equals nothing.
    NotANumber,
    /// It holds an option directly in an option, whose two empty forms
    /// would read back as one.
    OptionInOption,
    /// It nests deeper than any reader follows.
    TooDeep,
    /// It is longer than any reader takes.
    TooLong,
    /// Another reason, in English: the command is internal, or a type's own
    /// serde implementation refuses the value.
    Other(String),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            EncodeError::NotANumber => "a number in it is NaN",
            EncodeError::OptionInOption => "it holds an option in an option",
            EncodeError::TooDeep => "it nests too deep",
            EncodeError::TooLong => "it is too long",
            EncodeError::Other(why) => why,
        })
    }
}

impl std::error::Error for EncodeError {}

impl ser::Error for EncodeError {
    fn custom<T: fmt::Display>(why: T) -> EncodeError {
        EncodeError::Other(why.to_string())
    }
}

/// The encoding of what `give` hands the writer.
pub(crate) fn write_with(
    give: impl FnOnce(Writer<'_>) -> Result<(), EncodeError>,
) -> Result<Vec<u8>, EncodeError> {
    let mut bytes = Vec::new();
    let mut room = MOST_ITEMS;
    give(Writer { bytes: &mut bytes, room: &mut room, depth: 0 })?;
    if bytes.len() > LONGEST { Err(EncodeError::TooLong) } else { Ok(bytes) }
}

/// The major types of RFC 8949, section 3.1.
pub(super) mod major {
    pub(in super::super) const UNSIGNED: u8 = 0;
    pub(in super::super) const NEGATIVE: u8 = 1;
    pub(in super::super) const BYTES: u8 = 2;
    pub(in super::super) const TEXT: u8 = 3;
    pub(in super::super) const ARRAY: u8 = 4;
    pub(in super::super) const MAP: u8 = 5;
    pub(in super::super) const TAG: u8 = 6;
    pub(in super::super) const SIMPLE: u8 = 7;
}

/// The first bytes of the values of major type 7 that the encoding has.
pub(super) mod simple {
    pub(in super::super) const FALSE: u8 = 0xf4;
    pub(in super::super) const TRUE: u8 = 0xf5;
    pub(in super::super) const NULL: u8 = 0xf6;
    pub(in super::super) const F32: u8 = 0xfa;
    pub(in super::super) const F64: u8 = 0xfb;
}

/// Writes one value at the end of `bytes`.
pub(crate) struct Writer<'a> {
    bytes: &'a mut Vec<u8>,
    /// How many more items the value's lists can hold.
    room: &'a mut usize,
    /// How many arrays and maps it stands in.
    depth: u8,
}

/// Writes the head of an item: its major type and its count, in the
/// shortest form that holds it.
fn head(bytes: &mut Vec<u8>, major: u8, count: u64) {
    // The low five bits that say how many bytes the number takes after them.
    const ONE: u8 = 0b1_1000;
    const TWO: u8 = 0b1_1001;
    const FOUR: u8 = 0b1_1010;
    const EIGHT: u8 = 0b1_1011;
    let first = major << 5;
    // Each form is chosen by its first byte's low five bits.
    if let Ok(count) = u8::try_from(count) {
        if count < ONE {
            bytes.push(first | count);
        } else {
            bytes.extend([first | ONE, count]);
        }
    } else if let Ok(count) = u16::try_from(count) {
        bytes.push(first | TWO);
        bytes.extend(count.to_be_bytes());
    } else if let Ok(count) = u32::try_from(count) {
        bytes.push(first | FOUR);
        bytes.extend(count.to_be_bytes());
    } else {
        bytes.push(first | EIGHT);
        bytes.extend(count.to_be_bytes());
    }
}

/// The count of a length, which never passes 64 bits.
fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

fn text(bytes: &mut Vec<u8>, text: &str) {
    head(bytes, major::TEXT, count(text.len()));
    bytes.extend(text.as_bytes());
}

/// Writes `magnitude` as an integer of `major`, or as a bignum with the
/// tag `big` when it is past 64 bits.
fn integer(bytes: &mut Vec<u8>, major: u8, big: u64, magnitude: u128) {
    if let Ok(magnitude) = u64::try_from(magnitude) {
        head(bytes, major, magnitude);
        return;
    }
    let digits = magnitude.to_be_bytes();
    let digits = &digits[digits.iter().take_while(|byte| **byte == 0).count()..];
    head(bytes, major::TAG, big);
    head(bytes, major::BYTES, count(digits.len()));
    bytes.extend(digits);
}

impl<'a> Writer<'a> {
    fn unsigned(self, value: u128) {
        integer(self.bytes, major::UNSIGNED, tag::BIG, value);
    }

    /// A negative integer `n` is written as `-1 - n`, which is its bits
    /// turned over.
    fn signed(self, value: i128) {
        match u128::try_from(value) {
            Ok(value) => self.unsigned(value),
            Err(_) => {
                integer(self.bytes, major::NEGATIVE, tag::BIG_NEGATIVE, (!value).cast_unsigned());
            }
        }
    }

    /// The writer of the items of an array or a map that starts here.
    fn inside(self) -> Result<Writer<'a>, EncodeError> {
        if self.depth == DEEPEST {
            return Err(EncodeError::TooDeep);
        }
        Ok(Writer { depth: self.depth + 1, ..self })
    }

    /// The writer of the next item in the same place.
    fn next(&mut self) -> Writer<'_> {
        Writer { bytes: &mut *self.bytes, room: &mut *self.room, depth: self.depth }
    }

    /// Writes the head of a map of `length` fields, which [`Fields`] then
    /// takes.
    fn fields(self, length: usize) -> Result<Fields<'a>, EncodeError> {
        let to = self.inside()?;
        head(to.bytes, major::MAP, count(length));
        Ok(Fields { starts: Vec::with_capacity(length), length, to })
    }

    /// Writes the head of a map of one entry, `variant`.
    fn variant(self, variant: &str) -> Result<Writer<'a>, EncodeError> {
        let to = self.inside()?;
        head(to.bytes, major::MAP, 1);
        text(to.bytes, variant);
        Ok(to)
    }
}

/// The type of a value that DukUI's encoding does not have.
fn no_form(what: &str) -> EncodeError {
    EncodeError::Other(format!("the value encoding has no {what}"))
}

macro_rules! integers {
    ($($method:ident($kind:ty) => $as:ident;)*) => {$(
        fn $method(self, value: $kind) -> Result<(), EncodeError> {
            self.$as(value.into());
            Ok(())
        }
    )*};
}

impl<'a> ser::Serializer for Writer<'a> {
    type Ok = ();
    type Error = EncodeError;
    type SerializeSeq = Items<'a>;
    type SerializeTuple = Items<'a>;
    type SerializeTupleStruct = Items<'a>;
    type SerializeTupleVariant = Items<'a>;
    type SerializeMap = ser::Impossible<(), EncodeError>;
    type SerializeStruct = Fields<'a>;
    type SerializeStructVariant = Fields<'a>;

    integers! {
        serialize_i8(i8) => signed;
        serialize_i16(i16) => signed;
        serialize_i32(i32) => signed;
        serialize_i64(i64) => signed;
        serialize_i128(i128) => signed;
        serialize_u8(u8) => unsigned;
        serialize_u16(u16) => unsigned;
        serialize_u32(u32) => unsigned;
        serialize_u64(u64) => unsigned;
        serialize_u128(u128) => unsigned;
    }

    fn is_human_readable(&self) -> bool {
        false
    }

    fn serialize_bool(self, value: bool) -> Result<(), EncodeError> {
        self.bytes.push(if value { simple::TRUE } else { simple::FALSE });
        Ok(())
    }

    fn serialize_f32(self, value: f32) -> Result<(), EncodeError> {
        if value.is_nan() {
            return Err(EncodeError::NotANumber);
        }
        self.bytes.push(simple::F32);
        // Adding zero turns `-0.0` into `0.0` and changes nothing else.
        self.bytes.extend((value + 0.0).to_be_bytes());
        Ok(())
    }

    fn serialize_f64(self, value: f64) -> Result<(), EncodeError> {
        if value.is_nan() {
            return Err(EncodeError::NotANumber);
        }
        self.bytes.push(simple::F64);
        self.bytes.extend((value + 0.0).to_be_bytes());
        Ok(())
    }

    fn serialize_char(self, value: char) -> Result<(), EncodeError> {
        text(self.bytes, value.encode_utf8(&mut [0; 4]));
        Ok(())
    }

    fn serialize_str(self, value: &str) -> Result<(), EncodeError> {
        text(self.bytes, value);
        Ok(())
    }

    fn serialize_bytes(self, _value: &[u8]) -> Result<(), EncodeError> {
        Err(no_form("byte string"))
    }

    fn serialize_none(self) -> Result<(), EncodeError> {
        self.bytes.push(simple::NULL);
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(mut self, value: &T) -> Result<(), EncodeError> {
        let from = self.bytes.len();
        value.serialize(self.next())?;
        if self.bytes[from..] == [simple::NULL] {
            return Err(EncodeError::OptionInOption);
        }
        Ok(())
    }

    fn serialize_unit(self) -> Result<(), EncodeError> {
        Err(no_form("unit"))
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), EncodeError> {
        Err(no_form("unit"))
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<(), EncodeError> {
        text(self.bytes, variant);
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), EncodeError> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), EncodeError> {
        value.serialize(self.variant(variant)?)
    }

    fn serialize_seq(self, length: Option<usize>) -> Result<Items<'a>, EncodeError> {
        match length {
            Some(length) => self.serialize_tuple(length),
            None => Err(no_form("list of a length that is not known first")),
        }
    }

    fn serialize_tuple(self, length: usize) -> Result<Items<'a>, EncodeError> {
        let to = self.inside()?;
        head(to.bytes, major::ARRAY, count(length));
        Ok(Items { left: length, to })
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        length: usize,
    ) -> Result<Items<'a>, EncodeError> {
        self.serialize_tuple(length)
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        length: usize,
    ) -> Result<Items<'a>, EncodeError> {
        self.variant(variant)?.serialize_tuple(length)
    }

    /// No type of the commands folder is a map of the person's own keys.
    fn serialize_map(self, _length: Option<usize>) -> Result<Self::SerializeMap, EncodeError> {
        Err(no_form("map"))
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        length: usize,
    ) -> Result<Fields<'a>, EncodeError> {
        self.fields(length)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        length: usize,
    ) -> Result<Fields<'a>, EncodeError> {
        self.variant(variant)?.fields(length)
    }
}

/// The items of an array.
pub(crate) struct Items<'a> {
    to: Writer<'a>,
    /// How many the array's head says are still to come.
    left: usize,
}

impl Items<'_> {
    fn item<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), EncodeError> {
        self.left = self.left.checked_sub(1).ok_or_else(|| no_form("list longer than it said"))?;
        *self.to.room = self.to.room.checked_sub(1).ok_or(EncodeError::TooLong)?;
        value.serialize(self.to.next())
    }

    fn finish(self) -> Result<(), EncodeError> {
        if self.left == 0 { Ok(()) } else { Err(no_form("list shorter than it said")) }
    }
}

impl ser::SerializeSeq for Items<'_> {
    type Ok = ();
    type Error = EncodeError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), EncodeError> {
        self.item(value)
    }

    fn end(self) -> Result<(), EncodeError> {
        self.finish()
    }
}

impl ser::SerializeTuple for Items<'_> {
    type Ok = ();
    type Error = EncodeError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), EncodeError> {
        self.item(value)
    }

    fn end(self) -> Result<(), EncodeError> {
        self.finish()
    }
}

impl ser::SerializeTupleStruct for Items<'_> {
    type Ok = ();
    type Error = EncodeError;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), EncodeError> {
        self.item(value)
    }

    fn end(self) -> Result<(), EncodeError> {
        self.finish()
    }
}

impl ser::SerializeTupleVariant for Items<'_> {
    type Ok = ();
    type Error = EncodeError;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), EncodeError> {
        self.item(value)
    }

    fn end(self) -> Result<(), EncodeError> {
        self.finish()
    }
}

/// The fields of a map, written as they come and put in the order of their
/// keys at its end.
pub(crate) struct Fields<'a> {
    to: Writer<'a>,
    /// Where each field starts, and where its key ends.
    starts: Vec<(usize, usize)>,
    /// How many the map's head says there are.
    length: usize,
}

impl Fields<'_> {
    fn field<T: Serialize + ?Sized>(&mut self, name: &str, value: &T) -> Result<(), EncodeError> {
        let start = self.to.bytes.len();
        text(self.to.bytes, name);
        self.starts.push((start, self.to.bytes.len()));
        value.serialize(self.to.next())
    }

    /// Puts the fields in the order of RFC 8949, section 4.2.1: of the bytes
    /// of their encoded keys.
    fn finish(self) -> Result<(), EncodeError> {
        let Fields { to: Writer { bytes, .. }, starts, length } = self;
        if starts.len() != length {
            return Err(no_form("record of other fields than it said"));
        }
        let Some((from, _)) = starts.first().copied() else { return Ok(()) };
        let ends = starts.iter().skip(1).map(|(start, _)| *start).chain([bytes.len()]);
        let mut fields: Vec<(&[u8], &[u8])> = starts
            .iter()
            .zip(ends)
            .map(|((start, key), end)| (&bytes[*start..*key], &bytes[*start..end]))
            .collect();
        if fields.is_sorted_by(|one, next| one.0 < next.0) {
            return Ok(());
        }
        fields.sort_unstable_by_key(|(key, _)| *key);
        if !fields.is_sorted_by(|one, next| one.0 < next.0) {
            return Err(no_form("record with two fields of one name"));
        }
        let ordered: Vec<u8> = fields.iter().flat_map(|(_, field)| *field).copied().collect();
        bytes.truncate(from);
        bytes.extend(ordered);
        Ok(())
    }
}

impl ser::SerializeStruct for Fields<'_> {
    type Ok = ();
    type Error = EncodeError;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        name: &'static str,
        value: &T,
    ) -> Result<(), EncodeError> {
        self.field(name, value)
    }

    fn end(self) -> Result<(), EncodeError> {
        self.finish()
    }
}

impl ser::SerializeStructVariant for Fields<'_> {
    type Ok = ();
    type Error = EncodeError;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        name: &'static str,
        value: &T,
    ) -> Result<(), EncodeError> {
        self.field(name, value)
    }

    fn end(self) -> Result<(), EncodeError> {
        self.finish()
    }
}
