// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holding a schema of `userspace/schemas` to the program that reads its
//! file (design section 8), for the tests beside each reader: the schema's
//! keys against the reader's ([`Schema::keys`]), and the files the manual
//! shows and broken files made from them against both ([`hold`]).

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::{Kind, Severity, check};

/// A schema of the source tree.
pub struct Schema {
    name: String,
    json: Value,
    read: crate::Schema,
}

/// What a reader did with a text: `Ok` where it takes all of it, or else
/// what it says is wrong.
pub type Read = Result<(), String>;

/// A file the schema and the reader judge alike, or why they do not.
pub struct Difference {
    /// The broken file's label, or its start where it ends in `*`, as
    /// `type server*`.
    pub label: &'static str,
    /// Why one refuses what the other takes.
    pub why: &'static str,
}

/// The keys a serde reader takes where it refused one it does not know, as
/// its error `why` lists them: `expected one of` and their names.
#[must_use]
pub fn expected_keys(why: &str) -> BTreeSet<String> {
    let after =
        why.split_once("unknown field `").and_then(|(_, after)| after.split_once("expected "));
    let names = after.map_or("", |(_, names)| names);
    names.split('`').skip(1).step_by(2).map(str::to_string).collect()
}

/// The text of the file `path` of the source tree, named from `userspace`.
///
/// # Panics
///
/// If it cannot be read.
#[must_use]
pub fn source(path: &str) -> String {
    let path = format!("{}/../../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{path}: {why}"))
}

/// The blocks between ``` of the manual page `docs/man/PAGE.scd` that start
/// as a settings file does: what [`hold`] takes as examples, after the
/// blocks that are commands or output are left out by `is_file`.
///
/// # Panics
///
/// If the page cannot be read or has no such block.
#[must_use]
pub fn examples(page: &str, is_file: impl Fn(&str) -> bool) -> Vec<String> {
    let text = source(&format!("../docs/man/{page}.scd"));
    let mut blocks = Vec::new();
    let mut block: Option<String> = None;
    for line in text.lines() {
        if line.trim() == "```" {
            match block.take() {
                Some(text) => blocks.push(text),
                None => block = Some(String::new()),
            }
        } else if let Some(text) = &mut block {
            text.push_str(line.strip_prefix('\t').unwrap_or(line));
            text.push('\n');
        }
    }
    blocks.retain(|block| is_file(block));
    assert!(!blocks.is_empty(), "{page}: no example of the file");
    blocks
}

impl Schema {
    /// The schema `userspace/schemas/NAME.json`.
    ///
    /// # Panics
    ///
    /// If it cannot be read or used.
    #[must_use]
    pub fn of(name: &str) -> Schema {
        let text = source(&format!("schemas/{name}.json"));
        let read = crate::Schema::from_json(&text).unwrap_or_else(|why| panic!("{name}: {why}"));
        let json = serde_json::from_str(&text).expect("JSON");
        Schema { name: name.to_string(), json, read }
    }

    /// The keys of the object at `path`, its own being `""` and a key of a
    /// table or of the tables of a list `table.key`.
    ///
    /// # Panics
    ///
    /// If the schema has no such object.
    #[must_use]
    pub fn keys(&self, path: &str) -> BTreeSet<String> {
        let mut at = &self.json;
        for name in path.split('.').filter(|name| !name.is_empty()) {
            at = self.object(at).and_then(|at| at["properties"].get(name)).unwrap_or(&Value::Null);
        }
        let properties = self.object(at).and_then(|at| at["properties"].as_object());
        let properties = properties.unwrap_or_else(|| panic!("{}: no object `{path}`", self.name));
        properties.keys().cloned().collect()
    }

    /// The object's schema that `at` is, has as items or names by `$ref`.
    fn object<'a>(&'a self, mut at: &'a Value) -> Option<&'a Value> {
        loop {
            if let Some(to) = at.get("$ref").and_then(Value::as_str) {
                at = self.json.pointer(to.strip_prefix('#')?)?;
            } else if let Some(items) = at.get("items") {
                at = items;
            } else {
                return at.get("properties").map(|_| at);
            }
        }
    }

    /// The findings that call `text` wrong.
    #[must_use]
    pub fn mistakes(&self, kind: Kind, text: &str) -> Vec<String> {
        let found = check(text, kind, Some(&self.read), &|| false);
        let listed = found.listed.into_iter().filter(|f| f.severity == Severity::Mistake);
        listed.map(|f| format!("{} at {:?}", f.what.id(), &text[f.range])).collect()
    }
}

/// Holds `schema` to a reader: both take every file of `examples`, and each
/// broken file made from them is refused by both or neither, but for
/// `differences`. Each of those must be needed.
///
/// # Panics
///
/// On the first example one refuses, and with every broken file they judge
/// differently.
pub fn hold(
    schema: &Schema,
    kind: Kind,
    examples: &[String],
    reader: impl Fn(&str) -> Read,
    differences: &[Difference],
) {
    let mut broken = Vec::new();
    for example in examples {
        assert_eq!(schema.mistakes(kind, example), [""; 0], "the schema refuses:\n{example}");
        assert_eq!(reader(example), Ok(()), "the program refuses:\n{example}");
        let value = read_value(kind, example);
        broken_files(
            &value,
            &mut Vec::new(),
            &mut |label, value| {
                broken.push((label, write_value(kind, value)));
            },
            &value,
        );
    }
    let mut used = vec![false; differences.len()];
    let mut wrong = Vec::new();
    let mut seen = BTreeSet::new();
    let mut refused = 0;
    for (label, text) in &broken {
        if !seen.insert(text) {
            continue;
        }
        let by_schema = schema.mistakes(kind, text);
        let by_reader = reader(text);
        refused += usize::from(by_reader.is_err());
        if by_schema.is_empty() == by_reader.is_ok() {
            continue;
        }
        let excused = differences.iter().position(|one| match one.label.strip_suffix('*') {
            Some(start) => label.starts_with(start),
            None => one.label == label,
        });
        match excused {
            Some(one) => used[one] = true,
            None => {
                wrong.push(format!("{label}: schema {by_schema:?}, program {by_reader:?}\n{text}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} judged differently:\n{}", wrong.len(), wrong.join("\n"));
    for (one, used) in differences.iter().zip(used) {
        assert!(used, "no broken file needs the difference `{}`: {}", one.label, one.why);
    }
    assert!(refused > 0, "no broken file of {} is refused", seen.len());
}

fn read_value(kind: Kind, text: &str) -> Value {
    match kind {
        Kind::Toml => {
            let table: toml::Table = text.parse().expect("TOML");
            serde_json::to_value(table).expect("values JSON has")
        }
        _ => serde_json::from_str(text).expect("JSON"),
    }
}

fn write_value(kind: Kind, value: &Value) -> String {
    match kind {
        Kind::Toml => toml::to_string(value).expect("a table"),
        _ => value.to_string(),
    }
}

/// One step into a value.
#[derive(Clone)]
enum Step {
    Key(String),
    Item(usize),
}

fn label(what: &str, path: &[Step]) -> String {
    let mut out = format!("{what} ");
    for step in path {
        match step {
            Step::Key(key) if out.ends_with(' ') => out.push_str(key),
            Step::Key(key) => out.push_str(&format!(".{key}")),
            Step::Item(_) => out.push_str("[]"),
        }
    }
    out
}

/// `whole` with the value at `path` replaced by `change`, or taken out.
fn with(whole: &Value, path: &[Step], change: Option<Value>) -> Value {
    let Some((step, rest)) = path.split_first() else {
        return change.unwrap_or_default();
    };
    let mut out = whole.clone();
    match (step, &mut out) {
        (Step::Key(key), Value::Object(members)) if rest.is_empty() && change.is_none() => {
            members.remove(key);
        }
        (Step::Key(key), Value::Object(members)) => {
            let inner = with(&members[key], rest, change);
            members.insert(key.clone(), inner);
        }
        (Step::Item(item), Value::Array(items)) => items[*item] = with(&items[*item], rest, change),
        _ => {}
    }
    out
}

/// Every way `at`, the value at `path` of `whole`, is broken: another type,
/// a number or text far from what it was, a key misspelled, unknown or
/// missing.
fn broken_files(
    at: &Value,
    path: &mut Vec<Step>,
    out: &mut impl FnMut(String, &Value),
    whole: &Value,
) {
    let mut put = |what: &str, path: &[Step], change: Option<Value>| {
        out(label(what, path), &with(whole, path, change));
    };
    if !path.is_empty() {
        let others = [
            ("type-text", Value::from("zzz")),
            ("type-number", Value::from(7)),
            ("type-flag", Value::from(true)),
            ("type-list", Value::Array(vec![Value::from(7)])),
            ("type-table", Value::Object(Map::from_iter([("zzz".into(), Value::from(7))]))),
        ];
        let same = |other: &Value| std::mem::discriminant(other) == std::mem::discriminant(at);
        for (what, other) in others.into_iter().filter(|(_, other)| !same(other)) {
            put(what, path, Some(other));
        }
        match at {
            Value::Number(number) => {
                let number = number.as_i64().unwrap_or_default();
                for (what, other) in [
                    ("negative", -1),
                    ("zero", 0),
                    ("huge", 2_000_000_000),
                    ("over", number.saturating_mul(1000).max(101)),
                ] {
                    put(what, path, Some(Value::from(other)));
                }
                put("fraction", path, Some(Value::from(1.5)));
            }
            Value::String(text) => {
                put("empty", path, Some(Value::from("")));
                put("other-word", path, Some(Value::from(format!("{text} zzz"))));
            }
            Value::Array(_) => {
                put("empty", path, Some(Value::Array(Vec::new())));
            }
            _ => {}
        }
        if matches!(path.last(), Some(Step::Key(_))) {
            put("remove", path, None);
        }
    }
    match at {
        Value::Object(members) => {
            let mut more = members.clone();
            more.insert("zzz".into(), Value::from(1));
            put("unknown", path, Some(Value::Object(more)));
            for (key, value) in members {
                let mut renamed = members.clone();
                renamed.remove(key);
                renamed.insert(format!("{key}x"), value.clone());
                path.push(Step::Key(key.clone()));
                out(
                    label("misspelled", path),
                    &with(whole, &path[..path.len() - 1], Some(Value::Object(renamed))),
                );
                broken_files(value, path, out, whole);
                path.pop();
            }
        }
        Value::Array(items) => {
            for (item, value) in items.iter().enumerate() {
                path.push(Step::Item(item));
                broken_files(value, path, out, whole);
                path.pop();
            }
        }
        _ => {}
    }
}
