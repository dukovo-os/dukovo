// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a command still takes what it took in an earlier version, read
//! from the JSON Schemas of its arguments in the two manifests.
//!
//! What a script sends was right by the earlier schema, so the later one may
//! only take more: another choice, a wider range, an argument that may be
//! left out. The schemas are those that `dkv::actions` writes; of a word it
//! does not write, only the same is sure to take the same.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// The most references followed from one to the next: each is a type of the
/// app's own that is another, and a manifest from outside may have them go
/// round.
const REFERENCES_MAX: usize = 64;

/// How `now`, the schema of a command's arguments, takes less than `before`,
/// to end "the command, which version 1.2 had, ...".
pub(super) fn less(before: &Value, now: &Value) -> Option<String> {
    let mut pair = Pair { before, now, met: BTreeMap::new() };
    let (old, new) = (members(before, "properties"), members(now, "properties"));
    for (name, schema) in old {
        let Some(other) = new.iter().find(|(known, _)| known == &name).map(|(_, schema)| schema)
        else {
            return Some(format!("no longer takes `{name}`"));
        };
        if !pair.takes(other, schema) {
            return Some(format!("takes something else as `{name}`"));
        }
    }
    let had = words(before, "required");
    let needs = words(now, "required").into_iter().find(|name| !had.contains(name))?;
    Some(format!("needs `{needs}`, which it did not"))
}

/// The members of the object `key` of `schema`.
fn members<'v>(schema: &'v Value, key: &str) -> Vec<(&'v str, &'v Value)> {
    let object = schema.get(key).and_then(Value::as_object);
    object.into_iter().flatten().map(|(name, value)| (name.as_str(), value)).collect()
}

/// The words of the list `key` of `schema`.
fn words<'v>(schema: &'v Value, key: &str) -> BTreeSet<&'v str> {
    let list = schema.get(key).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_str).collect()
}

/// The two schemas whose parts are compared.
struct Pair<'v> {
    before: &'v Value,
    now: &'v Value,
    /// What is known of two types of the app's own, by their names: one that
    /// holds itself is taken for as good as the rest of it.
    met: BTreeMap<(&'v str, &'v str), bool>,
}

impl<'v> Pair<'v> {
    /// Whether `now` takes every value that `before` did.
    fn takes(&mut self, now: &'v Value, before: &'v Value) -> bool {
        let (Some((a, now)), Some((b, before))) =
            (resolved(self.now, now), resolved(self.before, before))
        else {
            return false;
        };
        let (Some(a), Some(b)) = (a, b) else { return self.accepts(now, before) };
        if let Some(known) = self.met.get(&(a, b)) {
            return *known;
        }
        self.met.insert((a, b), true);
        let takes = self.accepts(now, before);
        self.met.insert((a, b), takes);
        takes
    }

    /// [`Pair::takes`] of two schemas that refer to nothing themselves.
    fn accepts(&mut self, now: &'v Value, before: &'v Value) -> bool {
        // What took nothing is taken whole.
        if before.get("not") == Some(&serde_json::json!({})) {
            return true;
        }
        if let Some(choices) = choices(before) {
            return choices.iter().all(|choice| self.takes(now, choice));
        }
        if let Some(choices) = choices(now) {
            return choices.iter().any(|choice| self.takes(choice, before));
        }
        let Some(rules) = now.as_object() else { return now == before };
        rules.iter().all(|(rule, value)| self.keeps(rule, value, before))
    }

    /// Whether every value that `before` took keeps the rule `rule` of the
    /// later schema, whose value is `value`.
    fn keeps(&mut self, rule: &str, value: &'v Value, before: &'v Value) -> bool {
        let had = before.get(rule);
        match rule {
            "description" | "title" | "$defs" => true,
            "type" => had == Some(value) || value == "number" && had == Some(&"integer".into()),
            "enum" => {
                let one = before.get("const").map(std::slice::from_ref);
                let old = had.and_then(Value::as_array).map(Vec::as_slice).or(one);
                let new = value.as_array();
                old.zip(new).is_some_and(|(old, new)| old.iter().all(|word| new.contains(word)))
            }
            "minimum" | "minLength" | "minItems" => {
                had.and_then(Value::as_f64).zip(value.as_f64()).is_some_and(|(had, now)| now <= had)
            }
            "maximum" | "maxLength" | "maxItems" => {
                had.and_then(Value::as_f64).zip(value.as_f64()).is_some_and(|(had, now)| now >= had)
            }
            "items" => had.is_some_and(|had| self.takes(value, had)),
            "prefixItems" => {
                let lists = value.as_array().zip(had.and_then(Value::as_array));
                lists.is_some_and(|(new, old)| {
                    new.len() == old.len()
                        && new.iter().zip(old).all(|(new, old)| self.takes(new, old))
                })
            }
            "properties" => members(before, rule).into_iter().all(|(name, old)| {
                // One that is not named is refused by `additionalProperties`.
                value.get(name).is_none_or(|new| self.takes(new, old))
            }),
            "required" => {
                let had = words(before, rule);
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .all(|name| had.contains(name))
            }
            _ => had == Some(value),
        }
    }
}

/// `schema`, or what it refers to in `whole`, with the name of that; none for
/// a reference that leads nowhere.
fn resolved<'v>(whole: &'v Value, schema: &'v Value) -> Option<(Option<&'v str>, &'v Value)> {
    let (mut name, mut schema) = (None, schema);
    for _ in 0..REFERENCES_MAX {
        let Some(reference) = schema.get("$ref").and_then(Value::as_str) else {
            return Some((name, schema));
        };
        let to = reference.strip_prefix("#/$defs/")?;
        schema = whole.get("$defs")?.get(to)?;
        name = Some(to);
    }
    None
}

/// The schemas of which a value of `schema` is one, if it is a choice.
fn choices(schema: &Value) -> Option<&Vec<Value>> {
    schema.get("anyOf").or_else(|| schema.get("oneOf")).and_then(Value::as_array)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The schema of arguments `properties`, with the app's own `types`.
    fn arguments(properties: &Value, required: &[&str], types: &Value) -> Value {
        json!({ "type": "object", "properties": properties, "required": required,
                "additionalProperties": false, "$defs": types })
    }

    /// How a command whose one argument was `before` takes less as `now`.
    fn one(before: &Value, now: &Value) -> Option<String> {
        let whole = |of: &Value| arguments(&json!({ "x": of }), &["x"], &json!({}));
        less(&whole(before), &whole(now))
    }

    #[test]
    fn what_takes_more_than_before_takes_it_all_and_not_the_other_way() {
        let text = json!({ "type": "string" });
        let byte = json!({ "type": "integer", "minimum": 0, "maximum": 255 });
        let word = |words: &[&str]| json!({ "type": "string", "enum": words });
        let record = |properties: Value, required: &[&str]| {
            json!({ "type": "object", "properties": properties, "required": required,
                    "additionalProperties": false })
        };
        let list = |of: &Value| json!({ "type": "array", "items": of });
        let pair = |first: &Value| json!({ "type": "array", "prefixItems": [first, text], "minItems": 2, "maxItems": 2 });
        let wider = json!({ "type": "integer", "minimum": -5, "maximum": 300 });
        for (before, now) in [
            (word(&["a", "b"]), word(&["b", "c", "a"])),
            (
                word(&["a"]),
                json!({ "oneOf": [word(&["a"]), record(json!({ "b": text }), &["b"])] }),
            ),
            (word(&["a"]), text.clone()),
            (byte.clone(), wider.clone()),
            (byte.clone(), json!({ "type": "number" })),
            (json!({ "type": "string", "pattern": "^[0-9]+$" }), text.clone()),
            (text.clone(), json!({ "anyOf": [text, { "type": "null" }] })),
            (list(&byte), list(&wider)),
            (pair(&byte), pair(&wider)),
            (record(json!({ "a": text }), &["a"]), record(json!({ "a": text, "b": text }), &[])),
            (json!({ "not": {} }), text.clone()),
        ] {
            assert_eq!(one(&before, &now), None, "{before} to {now}");
            assert_eq!(one(&now, &now), None, "{now}");
            assert!(one(&now, &before).is_some(), "{now} to {before}");
        }
        let described = json!({ "type": "string", "description": "What it is called." });
        assert_eq!((one(&text, &described), one(&described, &text)), (None, None));
    }

    #[test]
    fn an_argument_may_become_one_that_can_be_left_out_and_not_the_other_way() {
        let text = json!({ "type": "string" });
        let maybe = json!({ "anyOf": [text, { "type": "null" }] });
        let of =
            |properties: Value, required: &[&str]| arguments(&properties, required, &json!({}));
        let needed = of(json!({ "x": text }), &["x"]);
        let left_out = of(json!({ "x": maybe, "y": maybe }), &[]);
        assert_eq!(less(&needed, &left_out), None);
        assert_eq!(less(&left_out, &needed).unwrap(), "takes something else as `x`");
        let more = of(json!({ "x": text, "y": text }), &["x", "y"]);
        assert_eq!(less(&needed, &more).unwrap(), "needs `y`, which it did not");
        assert_eq!(less(&more, &needed).unwrap(), "no longer takes `y`");
    }

    #[test]
    fn a_type_of_the_apps_own_goes_by_what_it_is_made_of() {
        // A row that holds rows, whose type is called `own`.
        let of = |own: &str, id: &str| {
            let row = json!({ "$ref": format!("#/$defs/{own}") });
            let properties =
                json!({ "id": { "type": id }, "rows": { "type": "array", "items": row } });
            let types = json!({ own: { "type": "object", "properties": properties } });
            arguments(&json!({ "x": row }), &["x"], &types)
        };
        assert_eq!(less(&of("a.row", "string"), &of("b.row", "string")), None);
        assert!(less(&of("a.row", "string"), &of("a.row", "integer")).is_some());
        let round = json!({ "$ref": "#/$defs/a" });
        let round = arguments(&json!({ "x": round }), &[], &json!({ "a": round }));
        assert!(less(&round, &round).is_some(), "a reference that goes round is no type");
    }
}
