// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file's values with their places in the text: one tree for JSON, TOML
//! and YAML, which a schema is held against.
//!
//! The nodes lie in one list and name each other by number, so a file nested
//! a million deep is built, walked and dropped without recursion, and an
//! alias of YAML is the number of the node it names, never a copy of it.

use std::collections::HashSet;
use std::ops::Range;

/// The number of a node in its [`Tree`].
pub(crate) type NodeId = usize;

/// One value and the bytes that wrote it.
#[derive(Debug)]
pub(crate) struct Node {
    pub range: Range<usize>,
    pub value: Value,
}

/// A key and its value in an object, with the bytes that wrote the key.
#[derive(Debug)]
pub(crate) struct Member {
    pub key: String,
    pub key_range: Range<usize>,
    pub value: NodeId,
}

/// What a node holds.
#[derive(Debug)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    /// A date or time of TOML, which no other format has.
    Date,
    Array(Vec<NodeId>),
    Object(Vec<Member>),
}

/// The values of one document.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    pub root: Option<NodeId>,
    /// The nodes whose value only the program that reads the file can tell,
    /// such as one with a tag of its own in YAML. Nothing is asked of them.
    pub unknown: HashSet<NodeId>,
}

impl Tree {
    pub(crate) fn add(&mut self, range: Range<usize>, value: Value) -> NodeId {
        self.nodes.push(Node { range, value });
        self.nodes.len() - 1
    }

    pub(crate) fn members(&self, id: NodeId) -> &[Member] {
        match &self.nodes[id].value {
            Value::Object(members) => members,
            _ => &[],
        }
    }

    /// Adds a child to the array or object `parent`.
    pub(crate) fn hold(&mut self, parent: NodeId, key: Option<(String, Range<usize>)>, id: NodeId) {
        match (&mut self.nodes[parent].value, key) {
            (Value::Array(items), _) => items.push(id),
            (Value::Object(members), Some((key, key_range))) => {
                members.push(Member { key, key_range, value: id });
            }
            // A value without a key in an object is one the reader has
            // already called a mistake.
            _ => {}
        }
    }
}
