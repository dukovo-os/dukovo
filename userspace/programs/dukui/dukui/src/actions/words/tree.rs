// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command's arguments as a tree that keeps what JSON loses: which values
//! are IDs, choices or dates, by the names their encoding gives them. A card
//! reads each by what it is (section 9.2 of the design).

use std::fmt;

use serde::ser::{self, Serialize};
use serde_json::{Map, Value as Json};

use crate::encoding::DIGITS;
use crate::folder::Entry;

/// One value of an argument.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    /// An empty `Option`.
    None,
    Bool(bool),
    /// A whole number, as its decimal digits.
    Int(String),
    /// A 64-bit or wider one, which JSON writes as a string.
    Wide(String),
    Float(f64),
    Str(String),
    List(Vec<Node>),
    /// A record's fields, by their names in the commands folder.
    Record(Vec<(String, Node)>),
    /// The value of a type of its own, by its name in the commands folder:
    /// an ID, a date.
    Named(String, Box<Node>),
    /// A choice of an enum.
    Choice {
        /// The enum's name.
        of: String,
        variant: String,
        /// The message a person reads for it, where its type said which.
        label: Option<Entry>,
    },
}

impl Node {
    /// The value as a client's arguments write it.
    pub(crate) fn to_json(&self) -> Json {
        match self {
            Node::None => Json::Null,
            Node::Bool(value) => Json::Bool(*value),
            Node::Int(digits) => {
                digits.parse::<i64>().map_or_else(|_| Json::String(digits.clone()), Json::from)
            }
            Node::Wide(digits) => Json::String(digits.clone()),
            Node::Float(value) => serde_json::Number::from_f64(*value)
                .map_or_else(|| Json::String(value.to_string()), Json::Number),
            Node::Str(text) => Json::String(text.clone()),
            Node::List(items) => Json::Array(items.iter().map(Node::to_json).collect()),
            Node::Record(fields) => Json::Object(
                fields
                    .iter()
                    .map(|(name, value)| (name.clone(), value.to_json()))
                    .collect::<Map<_, _>>(),
            ),
            Node::Named(_, inner) => inner.to_json(),
            Node::Choice { variant, .. } => Json::String(variant.clone()),
        }
    }
}

/// Why a value has no tree.
#[derive(Debug)]
pub(crate) struct NoTree(String);

impl fmt::Display for NoTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoTree {}

impl ser::Error for NoTree {
    fn custom<T: fmt::Display>(message: T) -> NoTree {
        NoTree(message.to_string())
    }
}

/// The serializer that makes a [`Node`].
pub(crate) struct Treed;

/// A list being made.
pub(crate) struct Items(Vec<Node>);

/// A record being made.
pub(crate) struct Fields(Vec<(String, Node)>);

macro_rules! digits {
    ($($method:ident: $kind:ty),*) => {$(
        fn $method(self, value: $kind) -> Result<Node, NoTree> {
            Ok(Node::Int(value.to_string()))
        }
    )*};
}

impl ser::Serializer for Treed {
    type Ok = Node;
    type Error = NoTree;
    type SerializeSeq = Items;
    type SerializeTuple = Items;
    type SerializeTupleStruct = Items;
    type SerializeTupleVariant = ser::Impossible<Node, NoTree>;
    type SerializeMap = ser::Impossible<Node, NoTree>;
    type SerializeStruct = Fields;
    type SerializeStructVariant = Fields;

    digits!(
        serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64,
        serialize_i128: i128, serialize_u8: u8, serialize_u16: u16, serialize_u32: u32,
        serialize_u64: u64, serialize_u128: u128
    );

    fn serialize_bool(self, value: bool) -> Result<Node, NoTree> {
        Ok(Node::Bool(value))
    }

    fn serialize_f32(self, value: f32) -> Result<Node, NoTree> {
        Ok(Node::Float(value.into()))
    }

    fn serialize_f64(self, value: f64) -> Result<Node, NoTree> {
        Ok(Node::Float(value))
    }

    fn serialize_char(self, value: char) -> Result<Node, NoTree> {
        Ok(Node::Str(value.to_string()))
    }

    fn serialize_str(self, value: &str) -> Result<Node, NoTree> {
        Ok(Node::Str(value.to_owned()))
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<Node, NoTree> {
        Ok(Node::List(value.iter().map(|byte| Node::Int(byte.to_string())).collect()))
    }

    fn serialize_none(self) -> Result<Node, NoTree> {
        Ok(Node::None)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Node, NoTree> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Node, NoTree> {
        Ok(Node::None)
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<Node, NoTree> {
        Ok(Node::None)
    }

    fn serialize_unit_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<Node, NoTree> {
        Ok(Node::Choice { of: name.to_owned(), variant: variant.to_owned(), label: None })
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Node, NoTree> {
        let inner = value.serialize(Treed)?;
        Ok(match inner {
            Node::Str(digits) if name == DIGITS => Node::Wide(digits),
            inner => Node::Named(name.to_owned(), Box::new(inner)),
        })
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Node, NoTree> {
        Ok(Node::Record(vec![(variant.to_owned(), value.serialize(Treed)?)]))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Items, NoTree> {
        Ok(Items(Vec::new()))
    }

    fn serialize_tuple(self, _: usize) -> Result<Items, NoTree> {
        Ok(Items(Vec::new()))
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Items, NoTree> {
        Ok(Items(Vec::new()))
    }

    fn serialize_tuple_variant(
        self,
        name: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, NoTree> {
        Err(NoTree(format!("`{name}` has unnamed fields, which no argument has")))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, NoTree> {
        Err(NoTree("no argument is a map".to_owned()))
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Fields, NoTree> {
        Ok(Fields(Vec::new()))
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Fields, NoTree> {
        Ok(Fields(vec![(String::new(), Node::Str(variant.to_owned()))]))
    }
}

macro_rules! listed {
    ($($of:ident::$add:ident),*) => {$(
        impl ser::$of for Items {
            type Ok = Node;
            type Error = NoTree;

            fn $add<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NoTree> {
                self.0.push(value.serialize(Treed)?);
                Ok(())
            }

            fn end(self) -> Result<Node, NoTree> {
                Ok(Node::List(self.0))
            }
        }
    )*};
}

listed!(
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field
);

macro_rules! recorded {
    ($($of:ident),*) => {$(
        impl ser::$of for Fields {
            type Ok = Node;
            type Error = NoTree;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                name: &'static str,
                value: &T,
            ) -> Result<(), NoTree> {
                self.0.push((name.to_owned(), value.serialize(Treed)?));
                Ok(())
            }

            fn end(self) -> Result<Node, NoTree> {
                Ok(Node::Record(self.0))
            }
        }
    )*};
}

recorded!(SerializeStruct, SerializeStructVariant);
