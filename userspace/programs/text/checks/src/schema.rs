// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JSON Schema (design section 7.3), for JSON, TOML and YAML alike: a file
//! is read to one [`Tree`] of values with places, and [`validate`] holds it
//! to the schema.
//!
//! The validator is our own. A schema is a stranger's too, and it must not
//! be able to do more than make a check slow for a second: nothing here
//! fetches or opens anything, references stay inside the schema, and the
//! work ends at a time limit and when the app says stop.
//!
//! The keywords: `type`, `enum`, `const`, `properties`, `patternProperties`,
//! `additionalProperties`, `propertyNames`, `required`,
//! `dependentRequired`, `minProperties`, `maxProperties`, `items`,
//! `prefixItems`, `additionalItems`, `contains`, `minItems`, `maxItems`,
//! `uniqueItems`, `minLength`, `maxLength`, `pattern`, the bounds of
//! numbers, `multipleOf`, `allOf`, `anyOf`, `oneOf`, `not`, `if`, `$ref`,
//! and for [`Schema::about`] `title` and `description`. Any other keyword,
//! `format` among them, asks nothing of a value, as the standard allows.
//!
//! A `pattern` in a form that Rust's expressions lack, such as a look ahead,
//! asks nothing either: a file is never called wrong for what the check
//! cannot tell. Where a value fits but for a keyword that is not looked at
//! ([`UNREAD`]), `not`, `oneOf` and `if` take it as undecided and say
//! nothing.

mod about;
mod meant;
mod pattern;
mod validate;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::OnceLock;

use regex::Regex;

pub use about::About;
pub(crate) use validate::hold;

use crate::finding::{Report, Severity};
use crate::json::Flavor;
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::{NodeId, Tree, Value};
use crate::what::{Fact, excerpt};

/// The most bytes of a schema (design section 7.3).
pub const SCHEMA_BYTES_MAX: usize = 2 * 1024 * 1024;

/// How deep a schema may nest (design section 7.3).
pub const SCHEMA_DEPTH_MAX: usize = 64;

/// The most patterns that are compiled, each of which may keep a quarter of
/// a megabyte; the rest ask nothing.
const PATTERNS_MAX: usize = 1000;

/// The keywords that can refuse a value and are not looked at. All others
/// that are not known only describe.
const UNREAD: &[&str] = &[
    "format",
    "unevaluatedProperties",
    "unevaluatedItems",
    "dependentSchemas",
    "dependencies",
    "minContains",
    "maxContains",
    "$dynamicRef",
    "$recursiveRef",
    "disallow",
    "extends",
    "divisibleBy",
];

/// How the older versions of JSON Schema are named in `$schema`. In them a
/// `$ref` stands alone: the keywords beside it ask nothing.
const REFERENCE_ALONE: &[&str] = &["draft-03/", "draft-04/", "draft-06/", "draft-07/"];

/// Why a schema cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaError {
    /// It is over [`SCHEMA_BYTES_MAX`] bytes.
    TooLarge,
    /// It nests deeper than [`SCHEMA_DEPTH_MAX`].
    TooDeep,
    /// It is not JSON.
    NotJson,
    /// It refers to something outside itself, named here as far as a sentence
    /// shows it, which is never fetched.
    ReferenceOutside(String),
    /// It refers to a place it does not have.
    ReferenceMissing(String),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaError::TooLarge => write!(f, "the schema is over {SCHEMA_BYTES_MAX} bytes"),
            SchemaError::TooDeep => write!(f, "the schema nests deeper than {SCHEMA_DEPTH_MAX}"),
            SchemaError::NotJson => write!(f, "the schema is not JSON"),
            SchemaError::ReferenceOutside(to) => {
                write!(f, "the schema refers outside itself: {to}")
            }
            SchemaError::ReferenceMissing(to) => {
                write!(f, "the schema refers to what it does not have: {to}")
            }
        }
    }
}

impl std::error::Error for SchemaError {}

impl SchemaError {
    /// Every message an error is said with.
    pub const IDS: &'static [&'static str] = &[
        "schema-too-large",
        "schema-too-deep",
        "schema-not-json",
        "schema-reference-outside",
        "schema-reference-missing",
    ];

    /// The Fluent message that says it.
    pub fn id(&self) -> &'static str {
        match self {
            SchemaError::TooLarge => "schema-too-large",
            SchemaError::TooDeep => "schema-too-deep",
            SchemaError::NotJson => "schema-not-json",
            SchemaError::ReferenceOutside(_) => "schema-reference-outside",
            SchemaError::ReferenceMissing(_) => "schema-reference-missing",
        }
    }

    /// The arguments of the message, by name.
    pub fn facts(&self) -> Vec<(&'static str, Fact<'_>)> {
        match self {
            SchemaError::ReferenceOutside(to) | SchemaError::ReferenceMissing(to) => {
                vec![("to", Fact::Words(to))]
            }
            SchemaError::TooLarge | SchemaError::TooDeep | SchemaError::NotJson => Vec::new(),
        }
    }
}

/// A schema, read and ready to hold files to.
#[derive(Debug)]
pub struct Schema {
    tree: Tree,
    root: NodeId,
    /// For each schema with a `$ref`, the schema it names.
    refers: HashMap<NodeId, NodeId>,
    /// For each object of the schema, its keys, so that a look is quick.
    keys: HashMap<NodeId, HashMap<String, NodeId>>,
    /// The expressions of `pattern`, by the node of their text, and of
    /// `patternProperties`, by the node of the schema beside the key.
    patterns: HashMap<NodeId, Pattern>,
    /// The schemas with a keyword of [`UNREAD`].
    undecided: HashSet<NodeId>,
    /// The schema is of a version in which a `$ref` stands alone.
    reference_alone: bool,
}

/// An expression of the schema, compiled when a value is first held to it: a
/// thousand of them take seconds, which count toward the time a check has.
#[derive(Debug)]
struct Pattern {
    written: String,
    compiled: OnceLock<Option<Regex>>,
}

impl Pattern {
    /// The expression, or none where Rust has no such one.
    fn expression(&self) -> Option<&Regex> {
        self.compiled.get_or_init(|| pattern::compile(&self.written)).as_ref()
    }
}

impl Schema {
    /// Reads `json` as a schema.
    ///
    /// # Errors
    ///
    /// [`SchemaError`] says why it cannot be used.
    pub fn from_json(json: &str) -> Result<Schema, SchemaError> {
        if json.len() > SCHEMA_BYTES_MAX {
            return Err(SchemaError::TooLarge);
        }
        let stop = Stop::new(&|| false);
        let mut report = Report::default();
        let lines = Lines::new(json);
        let tree = crate::json::check(json, Flavor::Strict, true, &lines, &stop, &mut report);
        if report.found().iter().any(|finding| finding.severity == Severity::Mistake) {
            return Err(SchemaError::NotJson);
        }
        let Some(root) = tree.root else {
            return Err(SchemaError::NotJson);
        };
        let keys = keys(&tree, root)?;
        let mut schema = Schema {
            tree,
            root,
            refers: HashMap::new(),
            keys,
            patterns: HashMap::new(),
            undecided: HashSet::new(),
            reference_alone: false,
        };
        schema.reference_alone = schema
            .get(root, "$schema")
            .and_then(|version| schema.string(version))
            .is_some_and(|version| REFERENCE_ALONE.iter().any(|old| version.contains(old)));
        schema.resolve()?;
        Ok(schema)
    }

    /// The value of `key` in the object `node` of the schema.
    fn get(&self, node: NodeId, key: &str) -> Option<NodeId> {
        self.keys.get(&node)?.get(key).copied()
    }

    fn string(&self, node: NodeId) -> Option<&str> {
        match &self.tree.nodes[node].value {
            Value::String(string) => Some(string),
            _ => None,
        }
    }

    fn items(&self, node: NodeId) -> &[NodeId] {
        match &self.tree.nodes[node].value {
            Value::Array(items) => items,
            _ => &[],
        }
    }

    /// The schemas that `node` holds directly, those of data left aside: a
    /// `$ref` inside an `enum` is a value like any other.
    fn within(&self, node: NodeId) -> Vec<NodeId> {
        let mut within = Vec::new();
        for member in self.tree.members(node) {
            let value = member.value;
            match member.key.as_str() {
                "properties" | "patternProperties" | "$defs" | "definitions"
                | "dependentSchemas" => {
                    within.extend(self.tree.members(value).iter().map(|member| member.value));
                }
                "allOf" | "anyOf" | "oneOf" | "prefixItems" => {
                    within.extend_from_slice(self.items(value));
                }
                "items" => match &self.tree.nodes[value].value {
                    Value::Array(items) => within.extend_from_slice(items),
                    _ => within.push(value),
                },
                "additionalProperties"
                | "additionalItems"
                | "propertyNames"
                | "contains"
                | "not"
                | "if"
                | "then"
                | "else" => within.push(value),
                _ => {}
            }
        }
        within
    }

    /// Finds what each `$ref` names and notes each pattern, in every schema
    /// that the root leads to.
    fn resolve(&mut self) -> Result<(), SchemaError> {
        let anchors: HashMap<String, NodeId> = self
            .keys
            .keys()
            .filter_map(|&node| {
                let anchor = self.string(self.get(node, "$anchor")?)?;
                Some((anchor.to_string(), node))
            })
            .collect();
        let bases = self.bases();
        let mut seen = HashSet::new();
        let mut waiting = vec![self.root];
        while let Some(node) = waiting.pop() {
            if !seen.insert(node) {
                continue;
            }
            if let Some(reference) = self.get(node, "$ref") {
                let to = self.string(reference).unwrap_or_default().to_string();
                let base = bases.get(&node).copied().unwrap_or(self.root);
                let target = self.target(&to, base, &anchors)?;
                self.refers.insert(node, target);
                waiting.push(target);
            }
            if UNREAD.iter().any(|key| self.get(node, key).is_some()) {
                self.undecided.insert(node);
            }
            if let Some(pattern) = self.get(node, "pattern") {
                let written = self.string(pattern).unwrap_or_default().to_string();
                self.note_pattern(pattern, written);
            }
            if let Some(patterns) = self.get(node, "patternProperties") {
                let all: Vec<(String, NodeId)> = self
                    .tree
                    .members(patterns)
                    .iter()
                    .map(|member| (member.key.clone(), member.value))
                    .collect();
                for (pattern, value) in all {
                    self.note_pattern(value, pattern);
                }
            }
            waiting.extend(self.within(node));
        }
        Ok(())
    }

    fn note_pattern(&mut self, node: NodeId, written: String) {
        let compiled = OnceLock::new();
        if self.patterns.len() >= PATTERNS_MAX {
            // Past the limit nothing is compiled, and the pattern asks
            // nothing.
            compiled.get_or_init(|| None);
        }
        self.patterns.insert(node, Pattern { written, compiled });
    }

    /// For each schema inside one with an `$id` of its own, that one: a
    /// reference that starts with `#` is counted from it.
    fn bases(&self) -> HashMap<NodeId, NodeId> {
        let mut bases = HashMap::new();
        let mut waiting = vec![(self.root, self.root)];
        while let Some((node, base)) = waiting.pop() {
            let id = self.get(node, "$id").and_then(|id| self.string(id));
            let base = if id.is_some_and(|id| !id.starts_with('#')) { node } else { base };
            if base != self.root {
                bases.insert(node, base);
            }
            waiting.extend(self.items(node).iter().map(|&item| (item, base)));
            waiting.extend(self.tree.members(node).iter().map(|member| (member.value, base)));
        }
        bases
    }

    /// The schema that the reference `to` names: `#`, a JSON Pointer after
    /// it, or an `$anchor`, in the schema `base`. The schema's own `$id` may
    /// stand in front.
    fn target(
        &self,
        to: &str,
        base: NodeId,
        anchors: &HashMap<String, NodeId>,
    ) -> Result<NodeId, SchemaError> {
        let missing = || SchemaError::ReferenceMissing(excerpt(to));
        let (document, fragment) = to.split_once('#').unwrap_or((to, ""));
        let own = self.get(self.root, "$id").and_then(|id| self.string(id));
        let own = own.map(|id| id.trim_end_matches('#')).filter(|id| !id.is_empty());
        let base = match document {
            "" if to.is_empty() => return Err(missing()),
            "" => base,
            _ if own == Some(document) => self.root,
            _ => return Err(SchemaError::ReferenceOutside(excerpt(to))),
        };
        let fragment = percent_decoded(fragment);
        if !fragment.is_empty() && !fragment.starts_with('/') {
            return anchors.get(&fragment).copied().ok_or_else(missing);
        }
        let mut node = base;
        for step in fragment.split('/').skip(1) {
            let step = step.replace("~1", "/").replace("~0", "~");
            let item = step.parse::<usize>().ok();
            node = match &self.tree.nodes[node].value {
                Value::Array(items) => item.and_then(|item| items.get(item).copied()),
                _ => self.get(node, &step),
            }
            .ok_or_else(missing)?;
        }
        Ok(node)
    }
}

/// Each object's keys, and the depth of the whole schema held to its limit.
fn keys(
    tree: &Tree,
    root: NodeId,
) -> Result<HashMap<NodeId, HashMap<String, NodeId>>, SchemaError> {
    let mut keys = HashMap::new();
    let mut waiting = vec![(root, 1)];
    while let Some((node, depth)) = waiting.pop() {
        if depth > SCHEMA_DEPTH_MAX {
            return Err(SchemaError::TooDeep);
        }
        match &tree.nodes[node].value {
            Value::Array(items) => waiting.extend(items.iter().map(|&item| (item, depth + 1))),
            Value::Object(members) => {
                let mut of_node = HashMap::with_capacity(members.len());
                for member in members {
                    of_node.insert(member.key.clone(), member.value);
                    waiting.push((member.value, depth + 1));
                }
                keys.insert(node, of_node);
            }
            _ => {}
        }
    }
    Ok(keys)
}

/// `fragment` with its `%XX` bytes read, as a reference in a URI has them.
fn percent_decoded(fragment: &str) -> String {
    let mut bytes = Vec::with_capacity(fragment.len());
    let mut rest = fragment.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = (first == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
