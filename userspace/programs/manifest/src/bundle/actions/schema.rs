// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The JSON Schemas of an action's arguments and answer, as a manifest
//! holds them and actionsd hands them to clients.
//!
//! A client's validator runs what a schema says, and its model reads the
//! words in one, so a schema is read against a short list: the keywords and
//! the patterns the bundle build writes ([`pattern`]), references to the
//! schema's own `$defs` alone, and text without hidden characters. Anything
//! else is an error that names it.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use serde::Deserialize;
use serde::de::{self, Deserializer};
use serde_json::{Map, Value};

#[cfg(feature = "schema")]
use alloc::borrow::Cow;
#[cfg(feature = "schema")]
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

use super::{DESCRIPTION_MAX, check_description, is_kebab};
use crate::unseen::hides_characters;

/// The patterns a schema may hold, each the text of one of the commands
/// folder's types (dukui-commands(5), VALUES). A client's validator runs
/// them, so none backtracks.
pub mod pattern {
    /// `i64`, a decimal string.
    pub const I64: &str = "^-?[0-9]{1,19}$";
    /// `u64`.
    pub const U64: &str = "^[0-9]{1,20}$";
    /// `i128`.
    pub const I128: &str = "^-?[0-9]{1,39}$";
    /// `u128`.
    pub const U128: &str = "^[0-9]{1,39}$";
    /// `decimal`.
    pub const DECIMAL: &str = "^-?[0-9]+(\\.[0-9]+)?$";
    /// `duration`, as ISO 8601 has it.
    pub const DURATION: &str = "^P([0-9]+D)?(T([0-9]+H)?([0-9]+M)?([0-9]+(\\.[0-9]+)?S)?)?$";
    /// `time`, a time of day.
    pub const TIME: &str = "^[0-9]{2}:[0-9]{2}(:[0-9]{2}(\\.[0-9]{1,9})?)?$";
    /// `url`: a scheme and a colon at least.
    pub const URL: &str = "^[A-Za-z][A-Za-z0-9+.-]*:";
}

/// Every pattern of [`pattern`].
pub const PATTERNS: [&str; 8] = [
    pattern::I64,
    pattern::U64,
    pattern::I128,
    pattern::U128,
    pattern::DECIMAL,
    pattern::DURATION,
    pattern::TIME,
    pattern::URL,
];

/// The patterns of an integer written as text, which an ID may have.
const INTEGERS: [&str; 4] = [pattern::I64, pattern::U64, pattern::I128, pattern::U128];

/// The formats a schema may name.
const FORMATS: [&str; 2] = ["date", "date-time"];

/// The types a schema may name.
const TYPES: [&str; 7] = ["array", "boolean", "integer", "null", "number", "object", "string"];

/// The keyword of a text in an answer that somebody else wrote, such as a
/// file's name. actionsd hands a client's model such texts apart from the
/// answer, as data (ADR 1267). `x-` begins what is no keyword of JSON Schema,
/// so a validator passes it over.
pub const QUOTED: &str = "x-dukovo-quoted";

/// Where a reference in a schema leads: its own `$defs`.
const DEFS: &str = "#/$defs/";

/// The longest choice of an enum, in characters.
const CHOICE_MAX: usize = 200;

/// The most parts `$defs` of one schema has, so that reading a manifest and
/// walking its schemas cost little whoever wrote it.
pub(super) const DEFS_MAX: usize = 256;

/// The most items of a list of yes or no answers, of fixed words or of IDs
/// that carries no data: a longer one spells out any text, by which it
/// names and in what order.
pub(super) const SMALL_LIST_MAX: u64 = 8;

/// A JSON Schema of an action's arguments or answer, with an object at its
/// root and only what the bundle build writes in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueSchema(Value);

impl ValueSchema {
    /// Reads `schema`.
    ///
    /// # Errors
    ///
    /// What in it no schema of an action has.
    pub fn new(schema: Value) -> Result<ValueSchema, String> {
        let defs = match schema.get("$defs") {
            None => BTreeSet::new(),
            Some(Value::Object(defs)) => defs.keys().map(String::as_str).collect(),
            Some(_) => return Err("$defs is an object in a schema".into()),
        };
        if defs.len() > DEFS_MAX {
            return Err(format!("more than {DEFS_MAX} types in one schema's $defs"));
        }
        check(&schema, &defs, true)?;
        let read = ValueSchema(schema);
        if let Some(name) = read.made_of_itself() {
            return Err(format!("$defs/{name} of a schema is made of itself, which nothing fits"));
        }
        Ok(read)
    }

    /// The schema as JSON.
    #[must_use]
    pub fn json(&self) -> &Value {
        &self.0
    }

    /// The names of the root's properties: the arguments, for the schema of
    /// an action's arguments.
    #[must_use]
    pub fn properties(&self) -> Vec<&str> {
        self.members().map(|(name, _)| name).collect()
    }

    fn members(&self) -> impl Iterator<Item = (&str, &Value)> {
        named(&self.0, "properties")
    }

    fn defs(&self) -> impl Iterator<Item = (&str, &Value)> {
        named(&self.0, "$defs")
    }

    fn def(&self, name: &str) -> Option<&Value> {
        self.0.get("$defs")?.get(name)
    }

    /// The part of `$defs` that `schema` refers to, if it is a reference.
    fn referred<'a>(&'a self, schema: &'a Value) -> Option<(&'a str, &'a Value)> {
        let name = schema.get("$ref")?.as_str()?.strip_prefix(DEFS)?;
        Some((name, self.def(name)?))
    }

    /// Checks the root, an object that takes no property it does not name;
    /// of a schema of arguments, that no property is one DukUI keeps, and
    /// that none holds a quoted text, which only an answer has.
    pub(super) fn check_root(&self, arguments: bool) -> Result<(), String> {
        if self.0.get("type").and_then(Value::as_str) != Some("object")
            || self.0.get("additionalProperties") != Some(&Value::Bool(false))
        {
            return Err("the schema is an object's, with \"additionalProperties\": false".into());
        }
        if arguments && let Some(name) = self.properties().into_iter().find(|n| !is_kebab(n)) {
            return Err(format!(
                "`{name}` is no argument's name: names are in kebab case, and those that begin \
                 with _ are DukUI's"
            ));
        }
        if arguments && self.quotes() {
            return Err(format!("an argument has no {QUOTED}: the client itself writes it"));
        }
        Ok(())
    }

    /// Whether an argument of this schema carries data from the client that
    /// sends it: anything but a `bool`, a choice of an enum the app declares,
    /// an ID (one of `ids`), or a list of at most `SMALL_LIST_MAX` of these.
    #[must_use]
    pub fn carries_data(&self, ids: &BTreeSet<&str>) -> bool {
        // Each schema to look at, and whether it is an item of a list, met
        // once for each of the two.
        let mut met = BTreeSet::new();
        let mut next: Vec<(&Value, bool)> =
            self.members().map(|(_, schema)| (schema, false)).collect();
        while let Some((schema, listed)) = next.pop() {
            if let Some((name, target)) = self.referred(schema) {
                if !ids.contains(name) && met.insert((name, listed)) {
                    next.push((target, listed));
                }
                continue;
            }
            if let Some(Value::Array(choices)) = schema.get("anyOf") {
                next.extend(choices.iter().map(|choice| (choice, listed)));
                continue;
            }
            match schema.get("type").and_then(Value::as_str) {
                Some("boolean" | "null") => {}
                Some("string") if schema.get("enum").is_some() => {}
                // The lengths of lists in a list spell out data too.
                Some("array") if !listed => {
                    let Some(items) = schema.get("items") else { return true };
                    let small = schema.get("maxItems").and_then(Value::as_u64);
                    if small.is_none_or(|most| most > SMALL_LIST_MAX) {
                        return true;
                    }
                    next.push((items, true));
                }
                _ => return true,
            }
        }
        false
    }

    /// Whether an argument of this schema is a link, or holds one.
    #[must_use]
    pub fn takes_link(&self) -> bool {
        let text = Value::from(pattern::URL);
        self.holds(|schema| schema.get("pattern") == Some(&text))
    }

    /// Whether an argument of this schema is what only the person can give,
    /// or holds it: nothing a client writes fits `{"not": {}}`.
    #[must_use]
    pub fn takes_the_persons(&self) -> bool {
        self.holds(|schema| schema.get("not").is_some())
    }

    /// Whether an answer of this schema has a text that somebody else wrote.
    #[must_use]
    pub fn quotes(&self) -> bool {
        self.holds(|schema| schema.get(QUOTED).is_some())
    }

    /// Whether a member's schema, or one inside it, is `sought`.
    fn holds(&self, sought: impl Fn(&Value) -> bool) -> bool {
        let mut met = BTreeSet::new();
        let mut next: Vec<&Value> = self.members().map(|(_, schema)| schema).collect();
        while let Some(schema) = next.pop() {
            if sought(schema) {
                return true;
            }
            if let Some((name, target)) = self.referred(schema)
                && met.insert(name)
            {
                next.push(target);
            }
            next.extend(inside(schema));
        }
        false
    }

    /// The first of `ids` that this schema has and that is no integer.
    pub(super) fn id_that_is_no_integer(&self, ids: &BTreeSet<&str>) -> Option<&str> {
        let integer = |schema: &Value| match schema.get("type").and_then(Value::as_str) {
            Some("integer") => true,
            Some("string") => schema
                .get("pattern")
                .and_then(Value::as_str)
                .is_some_and(|pattern| INTEGERS.contains(&pattern)),
            _ => false,
        };
        self.defs()
            .find(|(name, schema)| ids.contains(name) && !integer(schema))
            .map(|(name, _)| name)
    }

    /// A part of `$defs` that is one of its own choices or the same as
    /// itself, which a validator would follow without end. One walk goes
    /// through them all, depth first.
    fn made_of_itself(&self) -> Option<&str> {
        // Whether each part met is done with: one that is not, and is met
        // again, leads to itself.
        let mut done: BTreeMap<&str, bool> = BTreeMap::new();
        for (start, _) in self.defs() {
            if done.contains_key(start) {
                continue;
            }
            done.insert(start, false);
            let mut path = Vec::from([(start, self.choices_of(start))]);
            while let Some((name, choices)) = path.last_mut() {
                let Some(choice) = choices.pop() else {
                    done.insert(name, true);
                    path.pop();
                    continue;
                };
                match done.get(choice) {
                    Some(true) => {}
                    Some(false) => return Some(choice),
                    None => {
                        done.insert(choice, false);
                        path.push((choice, self.choices_of(choice)));
                    }
                }
            }
        }
        None
    }

    /// The parts of `$defs` that the part `name` is one of, or is the same
    /// as.
    fn choices_of(&self, name: &str) -> Vec<&str> {
        let mut found = Vec::new();
        let mut next: Vec<&Value> = self.def(name).into_iter().collect();
        while let Some(schema) = next.pop() {
            found.extend(self.referred(schema).map(|(target, _)| target));
            for key in ["anyOf", "oneOf"] {
                next.extend(schema.get(key).and_then(Value::as_array).into_iter().flatten());
            }
        }
        found
    }
}

/// The schemas `schema` holds by name under `key`.
fn named<'a>(schema: &'a Value, key: &str) -> impl Iterator<Item = (&'a str, &'a Value)> {
    let members = schema.get(key).and_then(Value::as_object);
    members.into_iter().flatten().map(|(name, schema)| (name.as_str(), schema))
}

/// The schemas right inside `schema`.
fn inside(schema: &Value) -> Vec<&Value> {
    let lists = ["anyOf", "oneOf", "prefixItems"];
    let mut found: Vec<&Value> = lists
        .iter()
        .filter_map(|key| schema.get(*key)?.as_array())
        .flatten()
        .chain(schema.get("items"))
        .collect();
    found.extend(named(schema, "properties").map(|(_, schema)| schema));
    found
}

/// Checks `schema` and every schema in it. `defs` are the names of the
/// root's `$defs`. serde_json reads at most 128 levels, which bounds how
/// deep this goes.
fn check(schema: &Value, defs: &BTreeSet<&str>, root: bool) -> Result<(), String> {
    let Value::Object(schema) = schema else {
        return Err(format!("a schema is an object, not {schema}"));
    };
    for (key, value) in schema {
        let fits = match key.as_str() {
            "type" => one_of(value, &TYPES),
            "format" => one_of(value, &FORMATS),
            "pattern" => one_of(value, &PATTERNS),
            "additionalProperties" => value == &Value::Bool(false),
            QUOTED => {
                value == &Value::Bool(true) && schema.get("type") == Some(&Value::from("string"))
            }
            "const" => value == &Value::Bool(true),
            // What only the person can give: nothing a client writes fits.
            "not" => value.as_object().is_some_and(Map::is_empty),
            "minItems" | "maxItems" | "minLength" | "maxLength" => value.is_u64(),
            "minimum" | "maximum" => value.is_number(),
            "description" => {
                let text = value.as_str().ok_or("a schema's description is text")?;
                check_description(text, DESCRIPTION_MAX)?;
                true
            }
            "enum" => is_choices(value),
            "required" => is_required(value, schema.get("properties")),
            "$ref" => value
                .as_str()
                .and_then(|to| to.strip_prefix(DEFS))
                .is_some_and(|n| defs.contains(n)),
            "items" => {
                check(value, defs, false)?;
                true
            }
            "anyOf" | "oneOf" | "prefixItems" => {
                let items = value.as_array().ok_or_else(|| format!("{key} is a list"))?;
                items.iter().try_for_each(|item| check(item, defs, false))?;
                !items.is_empty()
            }
            "properties" => check_members(value, defs)?,
            "$defs" if root => check_members(value, defs)?,
            _ => {
                return Err(format!("`{}` is not what an action's schema has", key.escape_debug()));
            }
        };
        if !fits {
            return Err(format!("{key} of an action's schema cannot be {value}"));
        }
    }
    Ok(())
}

/// Checks the schemas of `properties` or of `$defs`, whose names a
/// client's model reads.
fn check_members(members: &Value, defs: &BTreeSet<&str>) -> Result<bool, String> {
    let Value::Object(members) = members else { return Ok(false) };
    for (name, schema) in members {
        if !is_kebab(name) || name.len() > CHOICE_MAX {
            return Err(format!(
                "`{}` is not a name of the commands folder, which are in kebab case",
                name.escape_debug()
            ));
        }
        check(schema, defs, false)?;
    }
    Ok(true)
}

fn one_of(value: &Value, words: &[&str]) -> bool {
    value.as_str().is_some_and(|word| words.contains(&word))
}

/// Whether `value` is the choices of an enum: names, or words such as a
/// weekday's.
fn is_choices(value: &Value) -> bool {
    value.as_array().is_some_and(|choices| {
        !choices.is_empty()
            && choices.iter().all(|choice| {
                choice.as_str().is_some_and(|word| {
                    !word.is_empty() && word.len() <= CHOICE_MAX && !hides_characters(word)
                })
            })
    })
}

fn is_required(value: &Value, properties: Option<&Value>) -> bool {
    value.as_array().is_some_and(|names| {
        names.iter().all(|name| {
            name.as_str().is_some_and(|name| properties.and_then(|p| p.get(name)).is_some())
        })
    })
}

impl<'de> Deserialize<'de> for ValueSchema {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<ValueSchema, D::Error> {
        ValueSchema::new(Value::deserialize(d)?).map_err(de::Error::custom)
    }
}

#[cfg(feature = "schema")]
impl JsonSchema for ValueSchema {
    fn schema_name() -> Cow<'static, str> {
        "ValueSchema".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "description": "A JSON Schema with an object at its root, as the bundle build writes it",
            "properties": {
                "type": {"const": "object"},
                "properties": {"type": "object"},
                "required": {"type": "array", "items": {"type": "string"}},
                "additionalProperties": {"const": false},
                "$defs": {"type": "object"}
            },
            "required": ["type", "additionalProperties"],
            "additionalProperties": false
        })
    }
}
