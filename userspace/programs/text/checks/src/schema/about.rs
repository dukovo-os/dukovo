// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the schema says of the key at a place, for the tip over it.

use std::collections::HashSet;
use std::ops::Range;
use std::time::Instant;

use super::Schema;
use crate::kind::Kind;
use crate::tree::{NodeId, Tree, Value};

/// How many references and `allOf`, `anyOf` and `oneOf` are followed to find
/// a key's schema.
const FOLLOWED_MAX: usize = 64;

/// What a schema says of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// The key in the file.
    pub range: Range<usize>,
    /// The key's name.
    pub name: String,
    /// The schema's `title` of it.
    pub title: Option<String>,
    /// The schema's `description` of it.
    pub description: Option<String>,
    /// The types it takes, as JSON Schema names them; empty when any.
    pub types: Vec<String>,
}

/// One step from a value into another.
#[derive(Clone)]
enum Step {
    Key(String),
    Item(usize),
}

impl Schema {
    /// What the schema says of the key at byte `offset` of `text`, a file of
    /// `kind`: the key itself or a place in its value. None where the file
    /// has no key there or the schema says nothing of it.
    pub fn about(&self, text: &str, kind: Kind, offset: usize) -> Option<About> {
        let (tree, roots) = crate::values(text, kind);
        let (path, range) = roots.iter().find_map(|&root| key_at(&tree, root, offset))?;
        let Some(Step::Key(name)) = path.last() else {
            return None;
        };
        let until = Instant::now() + super::validate::TIME_MAX;
        let mut schemas = self.branches(self.root);
        for step in &path {
            schemas = schemas
                .iter()
                .flat_map(|&schema| self.step(schema, step, until))
                .flat_map(|schema| self.branches(schema))
                .take(FOLLOWED_MAX)
                .collect();
        }
        let first = |key: &str| {
            let found = schemas.iter().find_map(|&s| self.string(self.get(s, key)?));
            found.map(str::to_string)
        };
        let title = first("title");
        let description = first("description");
        let mut types = Vec::new();
        for &schema in &schemas {
            let Some(wanted) = self.get(schema, "type") else {
                continue;
            };
            let named = match self.string(wanted) {
                Some(one) => vec![one],
                None => self.items(wanted).iter().filter_map(|&t| self.string(t)).collect(),
            };
            for one in named {
                if !types.iter().any(|known| known == one) {
                    types.push(one.to_string());
                }
            }
        }
        if title.is_none() && description.is_none() && types.is_empty() {
            return None;
        }
        Some(About { range, name: name.clone(), title, description, types })
    }

    /// `schema` and every schema it stands for: what it refers to and the
    /// forms it combines.
    fn branches(&self, schema: NodeId) -> Vec<NodeId> {
        let mut all = vec![schema];
        let mut seen = HashSet::from([schema]);
        let mut at = 0;
        while at < all.len() && all.len() < FOLLOWED_MAX {
            let schema = all[at];
            at += 1;
            let referred = self.refers.get(&schema).copied();
            let combined = ["allOf", "anyOf", "oneOf"]
                .into_iter()
                .filter_map(|key| self.get(schema, key))
                .flat_map(|list| self.items(list).iter().copied());
            for next in referred.into_iter().chain(combined) {
                if seen.insert(next) {
                    all.push(next);
                }
            }
        }
        all
    }

    /// The schemas `schema` gives the value one `step` in.
    fn step(&self, schema: NodeId, step: &Step, until: Instant) -> Vec<NodeId> {
        let found: Vec<NodeId> = match step {
            Step::Key(key) => {
                let named = self.get(schema, "properties").and_then(|p| self.get(p, key));
                let matched = self
                    .get(schema, "patternProperties")
                    .map_or(&[][..], |p| self.tree.members(p))
                    .iter()
                    .take_while(|_| Instant::now() < until)
                    .filter(|pattern| {
                        let noted = self.patterns.get(&pattern.value);
                        let expression = noted.and_then(super::Pattern::expression);
                        expression.is_some_and(|expression| expression.is_match(key))
                    })
                    .map(|pattern| pattern.value);
                named.into_iter().chain(matched).collect()
            }
            Step::Item(number) => {
                let prefixed = self.get(schema, "prefixItems");
                let prefixed = prefixed.and_then(|p| self.items(p).get(*number).copied());
                prefixed.into_iter().collect()
            }
        };
        if !found.is_empty() {
            return found;
        }
        let rest = match step {
            Step::Key(_) => "additionalProperties",
            Step::Item(_) => "items",
        };
        self.get(schema, rest)
            .filter(|&rest| matches!(self.tree.nodes[rest].value, Value::Object(_)))
            .into_iter()
            .collect()
    }
}

/// The way to the key at `offset` below `root`, and the key's bytes: the key
/// that is there, or the closest around it whose value is.
fn key_at(tree: &Tree, root: NodeId, offset: usize) -> Option<(Vec<Step>, Range<usize>)> {
    // Each value on the way, with the number of the one it was found in.
    let mut ways: Vec<(Option<usize>, Step)> = Vec::new();
    let mut waiting: Vec<(NodeId, Option<usize>)> = vec![(root, None)];
    let mut seen = HashSet::new();
    let mut best: Option<(usize, usize, Range<usize>)> = None;
    while let Some((node, from)) = waiting.pop() {
        // An alias leads to a value twice, and it is looked at once.
        if !seen.insert(node) {
            continue;
        }
        match &tree.nodes[node].value {
            Value::Array(items) => {
                for (number, &item) in items.iter().enumerate() {
                    ways.push((from, Step::Item(number)));
                    waiting.push((item, Some(ways.len() - 1)));
                }
            }
            Value::Object(members) => {
                for member in members {
                    ways.push((from, Step::Key(member.key.clone())));
                    let way = ways.len() - 1;
                    waiting.push((member.value, Some(way)));
                    let value = &tree.nodes[member.value].range;
                    let on_key = member.key_range.start <= offset && offset <= member.key_range.end;
                    let length = if on_key {
                        0
                    } else if value.start <= offset && offset < value.end {
                        value.len()
                    } else {
                        continue;
                    };
                    if best.as_ref().is_none_or(|(shortest, ..)| length < *shortest) {
                        best = Some((length, way, member.key_range.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    let (_, mut way, range) = best?;
    let mut path = Vec::new();
    loop {
        let (from, step) = &ways[way];
        path.push(step.clone());
        match from {
            Some(from) => way = *from,
            None => break,
        }
    }
    path.reverse();
    Some((path, range))
}
