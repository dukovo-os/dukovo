// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stored value as TOML (section 21.1 of the design): the serializer
//! that makes a [`Tree`] of it, and what of an older file the tree keeps.
//!
//! What TOML has no form for is written so:
//!
//! - an integer of 64 or 128 bits is its decimal digits as a string, since
//!   TOML's integers end at `i64::MAX`;
//! - `None` is `{ none = true }`, never a missing key, which reads as the
//!   type's default;
//! - an enum's variant with content is a table of one key, its name;
//! - a map's keys are strings: a number, a `bool`, a `char` or a plain
//!   variant is written as its text.
//!
//! A tree tells a record, whose keys are the type's own, from a map, whose
//! keys are the person's data. [`Tree::keep_unknown`] puts back the keys of
//! the old file that a record does not know, which a newer version of the
//! app wrote, and never a map's, which the person removed. Which keys those
//! are is told by the value that was read ([`Unknown`]): a key the type
//! knows and leaves out is one the app cleared.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use serde::de::DeserializeOwned;
use serde::ser::{self, Serialize};
use toml::{Table, Value};

use super::{VERSION_KEY, decode};
use crate::encoding::DIGITS;

/// The key of the table `None` is written as.
pub(super) const NONE: &str = "none";

/// Why a value has no stored form: a map keyed by something that has no
/// text, or an error of a field's own type.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoForm(pub(crate) String);

impl fmt::Display for NoForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoForm {}

impl ser::Error for NoForm {
    fn custom<T: fmt::Display>(message: T) -> NoForm {
        NoForm(message.to_string())
    }
}

/// A stored value, before it is TOML.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tree {
    Leaf(Value),
    /// The digits of a large integer.
    Digits(String),
    List(Vec<Tree>),
    /// Keys of the person's data.
    Map(BTreeMap<String, Tree>),
    /// Keys of the type's own.
    Record(BTreeMap<String, Tree>),
}

impl Tree {
    /// The tree of `value`.
    pub(crate) fn of<T: Serialize + ?Sized>(value: &T) -> Result<Tree, NoForm> {
        value.serialize(Encoder)
    }

    /// The tree of `value`, once it is sure to read back. A type that serde
    /// reads through a buffer of its own, one with `tag`, `untagged` or
    /// `flatten`, does not say what it expects, so it takes neither digits
    /// for a large integer nor `{ none = true }` for `None`.
    ///
    /// It reads the value and encodes it a second time. That costs less than
    /// the write it comes before, which syncs the disk, but the time and the
    /// memory grow with the value, so it is for the blocking pool.
    pub(crate) fn that_reads_back<T: Serialize + DeserializeOwned>(
        value: &T,
    ) -> Result<Tree, NoForm> {
        let tree = Tree::of(value)?;
        let read: T = decode::read(tree.clone().into_value())
            .map_err(|why| NoForm(format!("it would not read back: {why}")))?;
        match tree.read_as_another(&Tree::of(&read)?) {
            Some(field) => Err(NoForm(format!(
                "`{field}`: an integer in it would read back as text, or the other way round"
            ))),
            None => Ok(tree),
        }
    }

    /// The field of this record whose digits `again`, what was read back of
    /// it, holds as something else, or the other way round, as an `untagged`
    /// type of an ID or a name does. The leaves are counted, since a set
    /// reads back in another order.
    fn read_as_another(&self, again: &Tree) -> Option<&str> {
        let (Tree::Record(fields), Tree::Record(again)) = (self, again) else { return None };
        let changed = |(name, field): &(&String, &Tree)| {
            let Some(again) = again.get(*name) else { return false };
            let ((digits, others), (digits_again, others_again)) = (field.leaves(), again.leaves());
            (digits_again < digits && others_again > others)
                || (digits_again > digits && others_again < others)
        };
        fields.iter().find(changed).map(|(name, _)| name.as_str())
    }

    /// How many integers written as digits the tree holds, and how many
    /// texts and other integers.
    fn leaves(&self) -> (usize, usize) {
        let sum = |(digits, others): (usize, usize), tree: &Tree| {
            let (more_digits, more_others) = tree.leaves();
            (digits + more_digits, others + more_others)
        };
        match self {
            Tree::Digits(_) => (1, 0),
            Tree::Leaf(Value::String(_) | Value::Integer(_)) => (0, 1),
            Tree::Leaf(_) => (0, 0),
            Tree::List(items) => items.iter().fold((0, 0), sum),
            Tree::Map(entries) | Tree::Record(entries) => entries.values().fold((0, 0), sum),
        }
    }

    pub(crate) fn into_value(self) -> Value {
        match self {
            Tree::Leaf(value) => value,
            Tree::Digits(digits) => Value::String(digits),
            Tree::List(items) => Value::Array(items.into_iter().map(Tree::into_value).collect()),
            Tree::Map(entries) | Tree::Record(entries) => Value::Table(table(entries)),
        }
    }

    /// The tree as a file's table, or none when it is not one.
    pub(crate) fn into_table(self) -> Option<Table> {
        match self {
            Tree::Map(entries) | Tree::Record(entries) => Some(table(entries)),
            Tree::Leaf(_) | Tree::Digits(_) | Tree::List(_) => None,
        }
    }

    /// Puts back what `unknown` holds under keys that the types do not know.
    pub(crate) fn keep_unknown(&mut self, unknown: &Unknown) {
        self.keep(&unknown.old, &unknown.read);
    }

    /// Puts back the keys of `old` that this tree's records do not have, and
    /// that `read`, the tree of the value `old` was read as, did not have
    /// either. Returns whether there were any.
    ///
    /// An item of a list is the old item whose known part it equals, or
    /// else the one with the same `id`, whatever their places: a list's
    /// items have no other name.
    fn keep(&mut self, old: &Value, read: &Tree) -> bool {
        match (self, old, read) {
            (Tree::Record(entries), Value::Table(old), Tree::Record(read)) => {
                // A type knows every key of its older versions, and has
                // done away with those it no longer writes.
                let known_version = match read.get(VERSION_KEY) {
                    Some(Tree::Leaf(version)) => Some(version),
                    _ => None,
                };
                if version(known_version) != version(old.get(VERSION_KEY)) {
                    return false;
                }
                let mut kept = false;
                for (key, old) in old {
                    match (entries.get_mut(key), read.get(key)) {
                        (Some(entry), Some(read)) => kept |= entry.keep(old, read),
                        (None, None) => {
                            entries.insert(key.clone(), Tree::Leaf(old.clone()));
                            kept = true;
                        }
                        // The app cleared the field, or set one that was
                        // left out.
                        _ => {}
                    }
                }
                kept
            }
            (Tree::Map(entries), Value::Table(old), Tree::Map(read)) => {
                entries.iter_mut().fold(false, |kept, (key, entry)| {
                    let old = old.get(key).zip(read.get(key));
                    old.is_some_and(|(old, read)| entry.keep(old, read)) || kept
                })
            }
            (Tree::List(items), Value::Array(old), Tree::List(read)) => {
                keep_in_items(items, old, read)
            }
            _ => false,
        }
    }

    /// The part of `old` this tree's records know, for telling whether an
    /// old item is this one.
    fn known_part(&self, old: &Value) -> Value {
        match (self, old) {
            (Tree::Record(entries), Value::Table(old)) => Value::Table(
                old.iter()
                    .filter_map(|(key, old)| Some((key.clone(), entries.get(key)?.known_part(old))))
                    .collect(),
            ),
            (Tree::Map(entries), Value::Table(old)) => Value::Table(
                old.iter()
                    .map(|(key, old)| {
                        let known = entries.get(key).map(|entry| entry.known_part(old));
                        (key.clone(), known.unwrap_or_else(|| old.clone()))
                    })
                    .collect(),
            ),
            (Tree::List(items), Value::Array(old)) => match record_among(items) {
                Some(shape) => Value::Array(old.iter().map(|old| shape.known_part(old)).collect()),
                None => old.clone().into(),
            },
            _ => old.clone(),
        }
    }
}

/// What a file holds under keys that the app's types do not know, which a
/// newer version of the app wrote.
#[derive(Clone)]
pub(crate) struct Unknown {
    /// The whole value as the file had it.
    old: Value,
    /// The tree of the value that was read from it.
    read: Tree,
}

impl Unknown {
    /// Of `old`, which was read as the value of the tree `read`; none when
    /// the types know all of it.
    pub(crate) fn of(old: Value, read: Tree) -> Option<Unknown> {
        read.clone().keep(&old, &read).then_some(Unknown { old, read })
    }
}

/// The version of a stored type that a file's `value` for it says.
fn version(value: Option<&Value>) -> i64 {
    value.and_then(Value::as_integer).unwrap_or(1)
}

/// A record among a list's items. They are of one type, so its keys are
/// those all of them know.
fn record_among(items: &[Tree]) -> Option<&Tree> {
    items.iter().find(|item| matches!(item, Tree::Record(_)))
}

fn table(entries: BTreeMap<String, Tree>) -> Table {
    entries.into_iter().map(|(key, entry)| (key, entry.into_value())).collect()
}

fn keep_in_items(items: &mut [Tree], old: &[Value], read: &[Tree]) -> bool {
    let Some(shape) = record_among(read) else { return false };
    let mut same: HashMap<String, Vec<(&Value, &Tree)>> = HashMap::new();
    let mut by_id: HashMap<String, (&Value, &Tree)> = HashMap::new();
    for (index, old) in old.iter().enumerate() {
        let read = read.get(index).unwrap_or(shape);
        let known = read.known_part(old);
        if known == *old {
            continue;
        }
        same.entry(known.to_string()).or_default().push((old, read));
        if let Some(id) = old.get("id") {
            by_id.insert(id.to_string(), (old, read));
        }
    }
    if same.is_empty() {
        return false;
    }
    let mut kept = false;
    for item in items {
        let value = item.clone().into_value();
        let found = same
            .get_mut(&value.to_string())
            .and_then(Vec::pop)
            .or_else(|| by_id.get(&value.get("id")?.to_string()).copied());
        if let Some((old, read)) = found {
            kept |= item.keep(old, read);
        }
    }
    kept
}

/// `None`, as a stored file says it.
fn none() -> Tree {
    Tree::Leaf(Value::Table(Table::from_iter([(NONE.to_owned(), Value::Boolean(true))])))
}

fn text(value: impl fmt::Display) -> Tree {
    Tree::Leaf(Value::String(value.to_string()))
}

fn digits(value: impl fmt::Display) -> Tree {
    Tree::Digits(value.to_string())
}

/// A table of one key: a variant with its content.
fn variant(name: &str, content: Tree) -> Tree {
    Tree::Map(BTreeMap::from([(name.to_owned(), content)]))
}

struct Encoder;

macro_rules! numbers {
    ($($method:ident: $kind:ty => |$value:ident| $tree:expr;)*) => {$(
        fn $method(self, $value: $kind) -> Result<Tree, NoForm> {
            Ok($tree)
        }
    )*};
}

impl ser::Serializer for Encoder {
    type Ok = Tree;
    type Error = NoForm;
    type SerializeSeq = Items;
    type SerializeTuple = Items;
    type SerializeTupleStruct = Items;
    type SerializeTupleVariant = VariantItems;
    type SerializeMap = Entries;
    type SerializeStruct = Fields;
    type SerializeStructVariant = VariantFields;

    numbers! {
        serialize_bool: bool => |value| Tree::Leaf(Value::Boolean(value));
        serialize_i8: i8 => |value| Tree::Leaf(Value::Integer(value.into()));
        serialize_i16: i16 => |value| Tree::Leaf(Value::Integer(value.into()));
        serialize_i32: i32 => |value| Tree::Leaf(Value::Integer(value.into()));
        serialize_u8: u8 => |value| Tree::Leaf(Value::Integer(value.into()));
        serialize_u16: u16 => |value| Tree::Leaf(Value::Integer(value.into()));
        serialize_u32: u32 => |value| Tree::Leaf(Value::Integer(value.into()));
        serialize_i64: i64 => |value| digits(value);
        serialize_i128: i128 => |value| digits(value);
        serialize_u64: u64 => |value| digits(value);
        serialize_u128: u128 => |value| digits(value);
        serialize_f64: f64 => |value| Tree::Leaf(Value::Float(value));
        serialize_char: char => |value| text(value);
        serialize_str: &str => |value| text(value);
    }

    fn serialize_f32(self, value: f32) -> Result<Tree, NoForm> {
        // The shortest digits that read back as the same `f32`, so that 0.1
        // is written as 0.1.
        let value = value.to_string().parse().unwrap_or_else(|_| f64::from(value));
        Ok(Tree::Leaf(Value::Float(value)))
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<Tree, NoForm> {
        let bytes = value.iter().map(|byte| Tree::Leaf(Value::Integer((*byte).into())));
        Ok(Tree::List(bytes.collect()))
    }

    fn serialize_none(self) -> Result<Tree, NoForm> {
        Ok(none())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Tree, NoForm> {
        let tree = value.serialize(Encoder)?;
        if super::decode::is_none(&tree.clone().into_value()) {
            return Err(NoForm("`Some` of what is written as `None` cannot be stored".to_owned()));
        }
        Ok(tree)
    }

    fn serialize_unit(self) -> Result<Tree, NoForm> {
        Ok(Tree::Record(BTreeMap::new()))
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Tree, NoForm> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Tree, NoForm> {
        Ok(text(variant))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Tree, NoForm> {
        match value.serialize(self)? {
            Tree::Leaf(Value::String(digits)) if name == DIGITS => Ok(Tree::Digits(digits)),
            tree => Ok(tree),
        }
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        name: &'static str,
        value: &T,
    ) -> Result<Tree, NoForm> {
        Ok(variant(name, value.serialize(self)?))
    }

    fn serialize_seq(self, length: Option<usize>) -> Result<Items, NoForm> {
        // The length is the field type's word, so it is only a hint.
        Ok(Items(Vec::with_capacity(length.unwrap_or(0).min(1024))))
    }

    fn serialize_tuple(self, length: usize) -> Result<Items, NoForm> {
        self.serialize_seq(Some(length))
    }

    fn serialize_tuple_struct(self, _name: &'static str, length: usize) -> Result<Items, NoForm> {
        self.serialize_seq(Some(length))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        length: usize,
    ) -> Result<VariantItems, NoForm> {
        Ok(VariantItems(variant, self.serialize_seq(Some(length))?))
    }

    fn serialize_map(self, _length: Option<usize>) -> Result<Entries, NoForm> {
        Ok(Entries { entries: BTreeMap::new(), key: None })
    }

    fn serialize_struct(self, _name: &'static str, _length: usize) -> Result<Fields, NoForm> {
        Ok(Fields(BTreeMap::new()))
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        length: usize,
    ) -> Result<VariantFields, NoForm> {
        Ok(VariantFields(variant, self.serialize_struct(variant, length)?))
    }
}

struct Items(Vec<Tree>);

impl ser::SerializeSeq for Items {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NoForm> {
        self.0.push(value.serialize(Encoder)?);
        Ok(())
    }

    fn end(self) -> Result<Tree, NoForm> {
        Ok(Tree::List(self.0))
    }
}

impl ser::SerializeTuple for Items {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NoForm> {
        ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> Result<Tree, NoForm> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleStruct for Items {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NoForm> {
        ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> Result<Tree, NoForm> {
        ser::SerializeSeq::end(self)
    }
}

struct VariantItems(&'static str, Items);

impl ser::SerializeTupleVariant for VariantItems {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NoForm> {
        ser::SerializeSeq::serialize_element(&mut self.1, value)
    }

    fn end(self) -> Result<Tree, NoForm> {
        Ok(variant(self.0, ser::SerializeSeq::end(self.1)?))
    }
}

struct Entries {
    entries: BTreeMap<String, Tree>,
    key: Option<String>,
}

impl ser::SerializeMap for Entries {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), NoForm> {
        let key = match key.serialize(Encoder)? {
            Tree::Leaf(Value::String(key)) | Tree::Digits(key) => key,
            Tree::Leaf(Value::Integer(key)) => key.to_string(),
            Tree::Leaf(Value::Boolean(key)) => key.to_string(),
            _ => return Err(NoForm("a map's key that has no text cannot be stored".to_owned())),
        };
        self.key = Some(key);
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NoForm> {
        let Some(key) = self.key.take() else {
            return Err(NoForm("a map's value came before its key".to_owned()));
        };
        self.entries.insert(key, value.serialize(Encoder)?);
        Ok(())
    }

    fn end(self) -> Result<Tree, NoForm> {
        Ok(Tree::Map(self.entries))
    }
}

struct Fields(BTreeMap<String, Tree>);

impl ser::SerializeStruct for Fields {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        name: &'static str,
        value: &T,
    ) -> Result<(), NoForm> {
        let named = |NoForm(why)| NoForm(format!("`{name}`: {why}"));
        self.0.insert(name.to_owned(), value.serialize(Encoder).map_err(named)?);
        Ok(())
    }

    fn end(self) -> Result<Tree, NoForm> {
        Ok(Tree::Record(self.0))
    }
}

struct VariantFields(&'static str, Fields);

impl ser::SerializeStructVariant for VariantFields {
    type Ok = Tree;
    type Error = NoForm;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        name: &'static str,
        value: &T,
    ) -> Result<(), NoForm> {
        ser::SerializeStruct::serialize_field(&mut self.1, name, value)
    }

    fn end(self) -> Result<Tree, NoForm> {
        Ok(variant(self.0, ser::SerializeStruct::end(self.1)?))
    }
}
