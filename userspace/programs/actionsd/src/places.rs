// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands where in an action's arguments and answers: which of their
//! values are IDs of the app's, by the schemas of its manifest, which name
//! an ID's type by a reference to `#/$defs/NAME`.
//!
//! The manifest's reader holds a schema to a short list of keywords, and
//! refuses one whose parts lead back to themselves
//! ([`ValueSchema::new`]), so following references ends. The values are
//! the app's or a client's, and may be anything JSON is.

use std::collections::BTreeSet;

use manifest::bundle::actions::{Action, QUOTED, VALUE};
use serde_json::Value;

/// The most ways a value may be written, by one schema, that are looked
/// at. Past that, nothing is known of the value, which is always the
/// careful answer: an enum of more variants with fields is none anybody
/// writes.
const CHOICES_MOST: usize = 64;

/// The longest ID, in characters: more than a number of 128 bits has.
/// Anything longer is not an ID of any app's.
pub const ID_MOST: usize = 64;

/// What one value may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place<'a> {
    /// An ID of this type, one of the manifest's `ids`.
    Id(&'a str),
    /// What this schema says, which refers to no other and offers no
    /// choice.
    Of(&'a Value),
}

/// A schema of an action's, and the app's types of IDs.
#[derive(Clone, Copy, Debug)]
pub struct Places<'a> {
    root: &'a Value,
    ids: &'a [String],
}

impl<'a> Places<'a> {
    /// The places in the arguments of `action`, whose app's `ids` are
    /// these.
    pub fn of_arguments(action: &'a Action, ids: &'a [String]) -> Places<'a> {
        Places { root: action.input_schema.json(), ids }
    }

    /// The schema of the argument `name`, if the action takes it.
    pub fn argument(self, name: &str) -> Option<&'a Value> {
        self.root.get("properties")?.get(name)
    }

    /// Finds each ID in `answer`, which `action` of the app with these
    /// `ids` gave: its type and its text. A value that could be an ID and
    /// something else is none.
    pub fn ids_in_answer(
        action: &'a Action,
        ids: &'a [String],
        answer: &Value,
        found: &mut dyn FnMut(&'a str, &str),
    ) {
        let Some(schema) = &action.output_schema else { return };
        let places = Places { root: schema.json(), ids };
        if action.output_wrapped {
            if let Some(schema) = places.argument(VALUE) {
                places.walk(schema, answer, found);
            }
        } else {
            places.walk(places.root, answer, found);
        }
    }

    /// serde_json reads at most 128 levels, which bounds how deep this
    /// goes.
    fn walk(self, schema: &'a Value, value: &Value, found: &mut dyn FnMut(&'a str, &str)) {
        let schema = match self.only(schema, value) {
            Some(Place::Id(kind)) => {
                if let Some(id) = id_text(value) {
                    found(kind, &id);
                }
                return;
            }
            Some(Place::Of(schema)) => schema,
            None => return,
        };
        match value {
            Value::Array(items) => {
                for (at, item) in items.iter().enumerate() {
                    if let Some(schema) = item_schema(schema, at) {
                        self.walk(schema, item, found);
                    }
                }
            }
            Value::Object(members) => {
                for (name, member) in members {
                    if let Some(schema) = member_schema(schema, name) {
                        self.walk(schema, member, found);
                    }
                }
            }
            _ => {}
        }
    }

    /// Has `take` put something in the place of each text in `answer`, whole
    /// as `action` declares it, that somebody else wrote. A text that may be
    /// one is taken for one. Nothing if the schema has too many choices to
    /// look at.
    pub fn take_quoted(
        action: &'a Action,
        answer: &mut Value,
        take: &mut dyn FnMut(&str) -> String,
    ) -> Option<()> {
        let Some(schema) = &action.output_schema else { return Some(()) };
        let places = Places { root: schema.json(), ids: &[] };
        places.take(&[places.root], answer, take)
    }

    /// Does what [`Places::take_quoted`] says to `value`, which one of
    /// `schemas` describes.
    fn take(
        self,
        schemas: &[&'a Value],
        value: &mut Value,
        take: &mut dyn FnMut(&str) -> String,
    ) -> Option<()> {
        let mut parts = Vec::new();
        for schema in schemas {
            parts.extend(self.fitting(schema, value)?.into_iter().filter_map(
                |place| match place {
                    Place::Of(schema) => Some(schema),
                    Place::Id(_) => None,
                },
            ));
        }
        match value {
            Value::String(text) if parts.iter().any(|part| part.get(QUOTED).is_some()) => {
                *text = take(text);
            }
            Value::Array(items) => {
                for (at, item) in items.iter_mut().enumerate() {
                    let schemas: Vec<_> =
                        parts.iter().filter_map(|part| item_schema(part, at)).collect();
                    self.take(&schemas, item, take)?;
                }
            }
            Value::Object(members) => {
                for (name, member) in members {
                    let schemas: Vec<_> =
                        parts.iter().filter_map(|part| member_schema(part, name)).collect();
                    self.take(&schemas, member, take)?;
                }
            }
            _ => {}
        }
        Some(())
    }

    /// What `value` is, by `schema`, when it can be one thing alone.
    pub fn only(self, schema: &'a Value, value: &Value) -> Option<Place<'a>> {
        match self.fitting(schema, value)?[..] {
            [place] => Some(place),
            _ => None,
        }
    }

    /// Everything that `value` can be by `schema`, or nothing for a schema
    /// with too many choices to look at.
    pub fn fitting(self, schema: &'a Value, value: &Value) -> Option<Vec<Place<'a>>> {
        let mut places = self.choices(schema)?;
        places.retain(|place| fits(*place, value));
        Some(places)
    }

    /// Everything that a value of `schema` can be, with each reference
    /// followed once; nothing if that is too much to look at.
    pub fn choices(self, schema: &'a Value) -> Option<Vec<Place<'a>>> {
        let mut met = BTreeSet::new();
        let mut places = Vec::new();
        let mut next = vec![schema];
        while let Some(schema) = next.pop() {
            if places.len() + next.len() > CHOICES_MOST {
                return None;
            }
            if let Some(name) = refers_to(schema) {
                if let Some(id) = self.ids.iter().find(|id| *id == name) {
                    places.push(Place::Id(id));
                } else if met.insert(name) {
                    next.push(self.root.get("$defs")?.get(name)?);
                }
                continue;
            }
            let choices = ["anyOf", "oneOf"].iter().filter_map(|key| schema.get(*key)?.as_array());
            let before = next.len();
            next.extend(choices.flatten());
            if next.len() == before {
                places.push(Place::Of(schema));
            }
        }
        Some(places)
    }
}

fn refers_to(schema: &Value) -> Option<&str> {
    schema.get("$ref")?.as_str()?.strip_prefix("#/$defs/")
}

/// The schema of the item at `at` of a list of `schema`.
fn item_schema(schema: &Value, at: usize) -> Option<&Value> {
    schema.get("prefixItems").and_then(|items| items.get(at)).or_else(|| schema.get("items"))
}

/// The schema of the member `name` of an object of `schema`.
fn member_schema<'a>(schema: &'a Value, name: &str) -> Option<&'a Value> {
    schema.get("properties")?.get(name)
}

/// The text of `value` if it can be an ID: a whole number, or one written
/// as text, just as it is written.
pub fn id_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => {
            let digits = text.strip_prefix('-').unwrap_or(text);
            let number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
            (number && text.len() <= ID_MOST).then(|| text.clone())
        }
        Value::Number(number) if number.is_i64() || number.is_u64() => Some(number.to_string()),
        _ => None,
    }
}

/// Whether `value` can stand at `place`, as far as telling its choices
/// apart needs: an object by its members, a text by the words it may be.
fn fits(place: Place<'_>, value: &Value) -> bool {
    let schema = match place {
        Place::Id(_) => return id_text(value).is_some(),
        Place::Of(schema) => schema,
    };
    if schema.get("not").is_some() {
        return false;
    }
    if schema.get("const").is_some_and(|only| only != value) {
        return false;
    }
    let words = schema.get("enum").and_then(Value::as_array);
    if words.is_some_and(|words| !words.contains(value)) {
        return false;
    }
    match (schema.get("type").and_then(Value::as_str), value) {
        (None, _)
        | (Some("null"), Value::Null)
        | (Some("boolean"), Value::Bool(_))
        | (Some("string"), Value::String(_))
        | (Some("number"), Value::Number(_))
        | (Some("array"), Value::Array(_)) => true,
        (Some("integer"), Value::Number(number)) => number.is_i64() || number.is_u64(),
        (Some("object"), Value::Object(members)) => {
            let required = schema.get("required").and_then(Value::as_array);
            let has = |name: &Value| name.as_str().is_some_and(|name| members.contains_key(name));
            required.is_none_or(|names| names.iter().all(has))
                && members.keys().all(|name| member_schema(schema, name).is_some())
        }
        _ => false,
    }
}
