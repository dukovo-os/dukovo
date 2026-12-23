// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! actionsd(8)'s check of a tool call's arguments against the schema of a
//! manifest's action, both of which come from programs it does not trust.
//! Nothing panics, and what the check lets through matches the schema, which
//! is what the client was given.
//!
//! The input is the schema as a manifest holds it, a newline, and the
//! arguments. The match is held to for a schema shaped as the bundle build
//! writes one ([`as_built`]), by a reading of JSON Schema of this target's
//! own; of any other schema the manifest crate takes, only that nothing
//! panics.

#![forbid(unsafe_code)]
#![no_main]

use actionsd::serve::check_arguments;
use libfuzzer_sys::fuzz_target;
use manifest::bundle::actions::{ValueSchema, pattern};
use serde_json::{Map, Value};

/// The most schemas the reading here looks at. Past it, nothing is said.
const STEPS_MOST: u32 = 4_000_000;

fuzz_target!(|data: &[u8]| {
    let Some(end) = data.iter().position(|byte| *byte == b'\n') else { return };
    let (schema, arguments) = data.split_at(end);
    let Ok(schema) = serde_json::from_slice(schema) else { return };
    let Ok(schema) = ValueSchema::new(schema) else { return };
    let Ok(arguments) = serde_json::from_slice::<Map<String, Value>>(arguments) else { return };
    let schema = schema.json();
    // The root of an action's arguments is an object's.
    if schema.get("type").and_then(Value::as_str) != Some("object")
        || check_arguments(schema, &arguments).is_err()
    {
        return;
    }
    if as_built(schema) && schema.get("$defs").is_none_or(all_as_built) {
        let mut steps = STEPS_MOST;
        let arguments = Value::Object(arguments);
        let matched = matches(schema, schema, &arguments, &mut steps);
        assert!(matched || steps == 0, "{arguments} was let through for {schema}");
    }
});

fn all_as_built(members: &Value) -> bool {
    members.as_object().is_some_and(|members| members.values().all(as_built))
}

/// Whether each keyword of `schema`, and of every schema in it, stands where
/// the bundle build puts it: a reference or a choice alone, and a bound
/// beside the type it bounds.
fn as_built(schema: &Value) -> bool {
    let Some(members) = schema.as_object() else { return false };
    let kind = members.get("type").and_then(Value::as_str);
    let alone = ["$ref", "anyOf", "oneOf", "not"];
    if let Some(one) = alone.iter().find(|key| members.contains_key(**key))
        && !members.keys().all(|key| key == one || key == "description" || key == "$defs")
    {
        return false;
    }
    members.iter().all(|(key, value)| match key.as_str() {
        "minLength" | "maxLength" | "pattern" | "format" => kind == Some("string"),
        "minimum" | "maximum" => matches!(kind, Some("integer" | "number")),
        "minItems" | "maxItems" => kind == Some("array"),
        "items" => kind == Some("array") && as_built(value),
        "prefixItems" => {
            kind == Some("array") && value.as_array().is_some_and(|all| all.iter().all(as_built))
        }
        "required" | "additionalProperties" => kind == Some("object"),
        "properties" => kind == Some("object") && all_as_built(value),
        "anyOf" | "oneOf" => value.as_array().is_some_and(|all| all.iter().all(as_built)),
        _ => true,
    })
}

/// Whether `value` matches `schema`, a part of `root`, as JSON Schema reads
/// the keywords a manifest may hold. A format is not read here.
fn matches(root: &Value, schema: &Value, value: &Value, steps: &mut u32) -> bool {
    let Some(left) = steps.checked_sub(1) else { return false };
    *steps = left;
    if let Some(name) = schema.get("$ref").and_then(Value::as_str) {
        let target = root.pointer(&name[1..]).expect("a reference that was checked");
        return matches(root, target, value, steps);
    }
    if schema.get("not").is_some() {
        return false;
    }
    // The build's choices are of kinds that no value is two of.
    if let Some(choices) = schema.get("anyOf").or_else(|| schema.get("oneOf")) {
        let mut choices = choices.as_array().into_iter().flatten();
        return choices.any(|one| matches(root, one, value, steps));
    }
    if schema.get("const").is_some_and(|only| only != value)
        || schema.get("enum").and_then(Value::as_array).is_some_and(|all| !all.contains(value))
    {
        return false;
    }
    let count = |key: &str| schema.get(key).and_then(Value::as_u64);
    let within = |least: &str, most: &str, length: usize| {
        count(least).is_none_or(|least| length as u64 >= least)
            && count(most).is_none_or(|most| length as u64 <= most)
    };
    match schema.get("type").and_then(Value::as_str) {
        None => true,
        Some("null") => value.is_null(),
        Some("boolean") => value.is_boolean(),
        Some(kind @ ("integer" | "number")) => value.as_number().is_some_and(|number| {
            (kind == "number" || number.is_i64() || number.is_u64())
                && schema.get("minimum").is_none_or(|low| !below(value, low))
                && schema.get("maximum").is_none_or(|high| !below(high, value))
        }),
        Some("string") => value.as_str().is_some_and(|text| {
            within("minLength", "maxLength", text.chars().count())
                && schema.get("pattern").and_then(Value::as_str).is_none_or(|p| follows(p, text))
        }),
        Some("array") => value.as_array().is_some_and(|items| {
            let fixed = schema.get("prefixItems").and_then(Value::as_array);
            within("minItems", "maxItems", items.len())
                && items.iter().enumerate().all(|(at, item)| {
                    let of = fixed.and_then(|all| all.get(at)).or_else(|| schema.get("items"));
                    of.is_none_or(|of| matches(root, of, item, steps))
                })
        }),
        Some("object") => value.as_object().is_some_and(|fields| {
            let properties = schema.get("properties");
            let required = schema.get("required").and_then(Value::as_array);
            let mut required = required.into_iter().flatten().filter_map(Value::as_str);
            required.all(|name| fields.contains_key(name))
                && fields.iter().all(|(name, value)| {
                    match properties.and_then(|all| all.get(name)) {
                        Some(of) => matches(root, of, value, steps),
                        None => schema.get("additionalProperties").is_none(),
                    }
                })
        }),
        Some(_) => false,
    }
}

/// Whether the number `one` is less than `other`, whole numbers to the last
/// digit.
fn below(one: &Value, other: &Value) -> bool {
    let whole = |number: &Value| {
        number.as_i64().map(i128::from).or_else(|| number.as_u64().map(i128::from))
    };
    match (whole(one), whole(other)) {
        (Some(one), Some(other)) => one < other,
        _ => one.as_f64() < other.as_f64(),
    }
}

/// Whether `text` follows `pattern`, one of the build's, read as the regular
/// expression it is.
fn follows(pattern: &str, text: &str) -> bool {
    assert!(
        [
            pattern::I64,
            pattern::U64,
            pattern::I128,
            pattern::U128,
            pattern::DECIMAL,
            pattern::DURATION,
            pattern::TIME,
            pattern::URL,
        ]
        .contains(&pattern)
    );
    let mut rest = pattern.strip_prefix('^').expect("each is held to the start").as_bytes();
    let whole = rest.ends_with(b"$");
    if whole {
        rest = &rest[..rest.len() - 1];
    }
    // The places in `text` the expression can end at.
    let ends = ends(rest, text.as_bytes(), &[0]);
    if whole { ends.contains(&text.len()) } else { !ends.is_empty() }
}

/// The places the sequence `expression` can end at when it starts at one of
/// `starts`: characters, `.`, classes, groups, and `?`, `+`, `*` and `{m,n}`
/// after them, which is all the patterns hold.
fn ends(mut expression: &[u8], text: &[u8], starts: &[usize]) -> Vec<usize> {
    let mut at = starts.to_vec();
    while !expression.is_empty() {
        let size = match expression[0] {
            b'\\' => 2,
            b'[' => 1 + expression.iter().position(|byte| *byte == b']').expect("a class ends"),
            b'(' => {
                let mut depth = 0;
                1 + expression
                    .iter()
                    .position(|byte| {
                        depth += i32::from(*byte == b'(') - i32::from(*byte == b')');
                        depth == 0
                    })
                    .expect("a group ends")
            }
            _ => 1,
        };
        let (atom, after) = expression.split_at(size);
        let (least, most, after) = match after.first() {
            Some(b'?') => (0, 1, &after[1..]),
            Some(b'+') => (1, usize::MAX, &after[1..]),
            Some(b'*') => (0, usize::MAX, &after[1..]),
            Some(b'{') => {
                let end = after.iter().position(|byte| *byte == b'}').expect("a count ends");
                let counts = std::str::from_utf8(&after[1..end]).expect("digits");
                let (least, most) = counts.split_once(',').unwrap_or((counts, counts));
                let number = |text: &str| text.parse::<usize>().expect("a number");
                (number(least), number(most), &after[end + 1..])
            }
            _ => (1, 1, after),
        };
        let mut reached = Vec::new();
        let mut now = at;
        let mut times = 0;
        while times <= most && !now.is_empty() {
            if times >= least {
                reached.extend(&now);
            }
            if times == most {
                break;
            }
            now = once(atom, text, &now);
            times += 1;
        }
        reached.sort_unstable();
        reached.dedup();
        at = reached;
        expression = after;
    }
    at
}

/// The places `atom` can end at when it starts at one of `starts`.
fn once(atom: &[u8], text: &[u8], starts: &[usize]) -> Vec<usize> {
    if atom[0] == b'(' {
        return ends(&atom[1..atom.len() - 1], text, starts);
    }
    let takes = |byte: u8| match atom {
        [b'\\', literal] => byte == *literal,
        [b'[', class @ .., b']'] => in_class(class, byte),
        [b'.'] => true,
        _ => atom == [byte],
    };
    let one = |start: &usize| text.get(*start).filter(|byte| takes(**byte)).map(|_| start + 1);
    starts.iter().filter_map(one).collect()
}

/// Whether the class written `class`, ranges and single characters, holds
/// `byte`.
fn in_class(mut class: &[u8], byte: u8) -> bool {
    loop {
        class = match class {
            [low, b'-', high, rest @ ..] if !(*low..=*high).contains(&byte) => rest,
            [_, b'-', _, ..] => return true,
            [one, rest @ ..] if *one != byte => rest,
            [_, ..] => return true,
            [] => return false,
        };
    }
}
