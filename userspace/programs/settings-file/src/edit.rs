// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One key of a settings file's text changed, and every other byte left as
//! it was.
//!
//! The text is JSON, which has no comments. `serde_json` reads it first
//! and refuses what is none, so that the walk below meets only whole
//! values: it finds where a key's value stands in the text and puts
//! another there. A key that is new goes after the last of its object, on
//! a line of its own where that one has one.
//!
//! An object that names a key twice has the value it names last, which is
//! `serde_json`'s reading of it, so that is the one that changes.

use std::ops::Range;

use serde_json::{Map, Value};

/// How far an object's keys stand in from it where this crate begins a
/// line.
const STEP: &str = "  ";

/// A key of an object and its value, as places in the text.
struct Member {
    key: String,
    /// Where the key's quotation mark is.
    start: usize,
    value: Range<usize>,
}

/// The first byte at `at` or after it that is no white space, or the
/// text's length.
fn past_space(text: &str, at: usize) -> usize {
    let rest = &text.as_bytes()[at..];
    at + rest.iter().take_while(|byte| byte.is_ascii_whitespace()).count()
}

/// Where the string that begins at `at` ends.
fn string_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut at = at + 1;
    while at < bytes.len() && bytes[at] != b'"' {
        at += if bytes[at] == b'\\' { 2 } else { 1 };
    }
    at + 1
}

/// Where the value that begins at `at` ends.
fn value_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut at = at;
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at = string_end(text, at);
                if depth == 0 {
                    return at;
                }
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth == 0 => return at,
            b'}' | b']' if depth == 1 => return at + 1,
            b'}' | b']' => depth -= 1,
            b',' if depth == 0 => return at,
            byte if depth == 0 && byte.is_ascii_whitespace() => return at,
            _ => {}
        }
        at += 1;
    }
    at
}

/// The members of the object that begins at `open`, in their order, and
/// where its closing brace is.
fn members(text: &str, open: usize) -> (Vec<Member>, usize) {
    let mut members = Vec::new();
    let mut at = past_space(text, open + 1);
    while text.as_bytes().get(at) == Some(&b'"') {
        let end = string_end(text, at);
        let key = serde_json::from_str::<String>(&text[at..end]).unwrap_or_default();
        // Past the colon.
        let begins = past_space(text, past_space(text, end) + 1);
        let ends = value_end(text, begins);
        members.push(Member { key, start: at, value: begins..ends });
        at = past_space(text, ends);
        if text.as_bytes().get(at) == Some(&b',') {
            at = past_space(text, at + 1);
        }
    }
    (members, at)
}

/// The white space before the thing at `at`, if that thing begins its
/// line.
fn line_of_its_own(text: &str, at: usize) -> Option<&str> {
    let begins = text[..at].rfind('\n')? + 1;
    let before = &text[begins..at];
    before.bytes().all(|byte| byte.is_ascii_whitespace()).then_some(before)
}

/// The white space the line that `at` is on begins with.
fn indent_of(text: &str, at: usize) -> &str {
    let begins = text[..at].rfind('\n').map_or(0, |end| end + 1);
    &text[begins..past_space(text, begins).min(at)]
}

/// `value` over as many lines as it takes, for a line that begins with
/// `indent`.
fn on_lines(value: &Value, indent: &str) -> String {
    // A line's end within a string is written `\n`, so each one here is
    // between two of the value's parts.
    format!("{value:#}").replace('\n', &format!("\n{indent}"))
}

/// `value` on one line, spaced as a person writes it.
fn on_one_line(value: &Value) -> String {
    let joined = |parts: Vec<String>| parts.join(", ");
    match value {
        Value::Array(list) => format!("[{}]", joined(list.iter().map(on_one_line).collect())),
        Value::Object(keys) => {
            let member = |(key, value): (&String, &Value)| {
                format!("{}: {}", Value::String(key.clone()), on_one_line(value))
            };
            format!("{{{}}}", joined(keys.iter().map(member).collect()))
        }
        plain => plain.to_string(),
    }
}

/// `value` within an object for each name of `within`, the first
/// outermost.
fn nested(within: &[&str], value: &Value) -> Value {
    within.iter().rev().fold(value.clone(), |inner, name| {
        Value::Object(Map::from_iter([((*name).to_owned(), inner)]))
    })
}

/// `text` with `put` in the place of `range`, and the end of a line at its
/// end, as any file of text has.
fn spliced(text: &str, range: Range<usize>, put: &str) -> String {
    let mut spliced = [&text[..range.start], put, &text[range.end..]].concat();
    if !spliced.ends_with('\n') {
        spliced.push('\n');
    }
    spliced
}

/// `text` with the key `key` and `value` as the last of the object that
/// begins at `open`.
fn with_one_more(text: &str, open: usize, key: &str, value: &Value) -> String {
    let key = Value::String(key.to_owned());
    let (members, close) = members(text, open);
    let Some(last) = members.last() else {
        let outer = indent_of(text, open);
        let indent = format!("{outer}{STEP}");
        let member = format!("\n{indent}{key}: {}\n{outer}", on_lines(value, &indent));
        return spliced(text, open + 1..close, &member);
    };
    let member = match line_of_its_own(text, last.start) {
        Some(indent) => format!(",\n{indent}{key}: {}", on_lines(value, indent)),
        None => format!(", {key}: {}", on_one_line(value)),
    };
    spliced(text, last.value.end..last.value.end, &member)
}

/// Checks that `text` is a settings file's, and gives where its object
/// begins.
fn begins(text: &str) -> Result<usize, String> {
    let root = serde_json::from_str::<Value>(text).map_err(|err| format!("not JSON: {err}"))?;
    if root.is_object() { Ok(past_space(text, 0)) } else { Err("not a JSON object".to_owned()) }
}

/// The text of a settings file that had `text`, or was not there, once
/// the key `key` in the objects `within`, the first outermost, has
/// `value`. An object that is not there is made. Everything else stays
/// as it was written. A key that has the value already gives `text`.
///
/// # Errors
///
/// Why the key cannot be put into the text, which is not to be written
/// over then: it is not what a settings file is, or something that is no
/// object stands where one of `within` is to be.
pub fn with(
    text: Option<&str>,
    within: &[&str],
    key: &str,
    value: &Value,
) -> Result<String, String> {
    let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
        return Ok(format!("{:#}\n", nested(within, &nested(&[key], value))));
    };
    let mut open = begins(text)?;
    for (depth, name) in within.iter().enumerate() {
        let (members, _) = members(text, open);
        let Some(member) = members.iter().rfind(|member| member.key == *name) else {
            let inner = nested(&within[depth + 1..], &nested(&[key], value));
            return Ok(with_one_more(text, open, name, &inner));
        };
        open = member.value.start;
        if text.as_bytes()[open] != b'{' {
            return Err(format!("`{}` is not an object", within[..=depth].join(".")));
        }
    }
    let (members, _) = members(text, open);
    let Some(member) = members.iter().rfind(|member| member.key == key) else {
        return Ok(with_one_more(text, open, key, value));
    };
    let old = &text[member.value.clone()];
    if serde_json::from_str::<Value>(old).is_ok_and(|old| old == *value) {
        return Ok(text.to_owned());
    }
    let listed = matches!(old.as_bytes().first(), Some(b'[' | b'{'));
    let new = if listed && !old.contains('\n') {
        on_one_line(value)
    } else {
        on_lines(value, indent_of(text, member.start))
    };
    Ok(spliced(text, member.value.clone(), &new))
}

/// `text`, a settings file's, without the key `key` in the objects
/// `within`. Everything else stays as it was written, an object that has
/// no key left among it. A key that is not there leaves the text as it
/// is.
///
/// # Errors
///
/// That the text is not what a settings file is.
pub fn without(text: &str, within: &[&str], key: &str) -> Result<String, String> {
    let mut text = text.to_owned();
    if text.trim().is_empty() {
        return Ok(text);
    }
    let mut root = begins(&text)?;
    for name in within {
        let (members, _) = members(&text, root);
        match members.iter().rfind(|member| member.key == *name) {
            Some(member) if text.as_bytes()[member.value.start] == b'{' => {
                root = member.value.start;
            }
            _ => return Ok(text),
        }
    }
    // Each place a file names the key: with the last alone gone, the one
    // before it would hold.
    loop {
        let (members, close) = members(&text, root);
        let Some(at) = members.iter().position(|member| member.key == key) else {
            return Ok(text);
        };
        let gone = match (at.checked_sub(1).map(|before| &members[before]), members.get(at + 1)) {
            (_, Some(next)) => members[at].start..next.start,
            (Some(before), None) => before.value.end..members[at].value.end,
            (None, None) => root + 1..close,
        };
        text = spliced(&text, gone, "");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FILE: &str = r#"{
    "theme": "dusk",
    "colors": { "filter": "red-green",   "strength": 60 },
    "screens": {
        "DEL U2720Q": {
            "scale": 1.5
        }
    },
    "list": ["a", "b"],

    "pointer": {}
}
"#;

    #[test]
    fn an_empty_or_blank_file_is_as_one_that_is_not_there() {
        for blank in ["", " \n\t"] {
            let none = with(None, &["look"], "size", &json!("larger")).unwrap();
            assert_eq!(with(Some(blank), &["look"], "size", &json!("larger")).unwrap(), none);
            assert_eq!(without(blank, &["look"], "size").unwrap(), blank);
            assert_eq!(crate::object_of("f", blank).unwrap(), Map::new());
        }
    }

    #[test]
    fn a_change_of_one_key_leaves_every_other_byte() {
        let after = with(Some(FILE), &["colors"], "strength", &json!(70)).unwrap();
        assert_eq!(after, FILE.replace("60", "70"));
        let after = with(Some(FILE), &["screens", "DEL U2720Q"], "scale", &json!(2)).unwrap();
        assert_eq!(after, FILE.replace("1.5", "2"));
        let after = with(Some(FILE), &[], "theme", &json!("a \"dawn\"\n")).unwrap();
        assert_eq!(after, FILE.replace("\"dusk\"", r#""a \"dawn\"\n""#));
        // A list written on one line stays on one.
        let after = with(Some(FILE), &[], "list", &json!(["b", "c", "d"])).unwrap();
        assert_eq!(after, FILE.replace(r#"["a", "b"]"#, r#"["b", "c", "d"]"#));
    }

    #[test]
    fn a_key_that_is_new_goes_last_in_its_object_and_is_written_as_its_neighbors_are() {
        let after = with(Some(FILE), &["colors"], "on", &json!(false)).unwrap();
        assert_eq!(after, FILE.replace("60 }", "60, \"on\": false }"));
        let after = with(Some(FILE), &["screens", "DEL U2720Q"], "turn", &json!(90)).unwrap();
        assert_eq!(after, FILE.replace("1.5", "1.5,\n            \"turn\": 90"));
        // An object with no key yet, and objects that are not there.
        let after = with(Some(FILE), &["pointer"], "speed", &json!(0.5)).unwrap();
        assert_eq!(after, FILE.replace("{}", "{\n      \"speed\": 0.5\n    }"));
        let after = with(Some(FILE), &["screens", "LG"], "use", &json!(false)).unwrap();
        let entry = "        },\n        \"LG\": {\n          \"use\": false\n        }\n    },";
        assert_eq!(after, FILE.replace("        }\n    },", entry));
        // On one line where its neighbors are, and the last line is ended.
        let after = with(Some(r#"{"a": {"b": 1}}"#), &["c", "d"], "e", &json!([1, {}])).unwrap();
        assert_eq!(after, "{\"a\": {\"b\": 1}, \"c\": {\"d\": {\"e\": [1, {}]}}}\n");
    }

    #[test]
    fn a_file_that_is_not_there_is_begun_with_the_key_in_its_objects() {
        let new = with(None, &["screens", "LG"], "scale", &json!(1.5)).unwrap();
        assert_eq!(
            new,
            "{\n  \"screens\": {\n    \"LG\": {\n      \"scale\": 1.5\n    }\n  }\n}\n"
        );
        assert_eq!(with(Some("{}\n"), &[], "a", &json!(1)).unwrap(), "{\n  \"a\": 1\n}\n");
    }

    #[test]
    fn a_key_that_has_the_value_already_changes_nothing() {
        for (within, key, value) in [
            (&["colors"][..], "strength", json!(60)),
            (&[][..], "list", json!(["a", "b"])),
            (&["screens"][..], "DEL U2720Q", json!({ "scale": 1.5 })),
        ] {
            assert_eq!(with(Some(FILE), within, key, &value).unwrap(), FILE);
        }
    }

    #[test]
    fn a_key_taken_away_takes_its_comma_and_its_line_with_it() {
        let after = without(FILE, &["colors"], "strength").unwrap();
        assert_eq!(after, FILE.replace(",   \"strength\": 60", ""));
        let after = without(FILE, &["colors"], "filter").unwrap();
        assert_eq!(after, FILE.replace("\"filter\": \"red-green\",   ", ""));
        let after = without(FILE, &[], "theme").unwrap();
        assert_eq!(after, FILE.replace("\"theme\": \"dusk\",\n    ", ""));
        assert_eq!(without("{\n  \"a\": [1,\n 2]\n}\n", &[], "a").unwrap(), "{}\n");
        // What is not there leaves the text.
        for (within, key) in [(&["colors"][..], "on"), (&["theme"][..], "a"), (&["x"][..], "a")] {
            assert_eq!(without(FILE, within, key).unwrap(), FILE);
        }
    }

    #[test]
    fn a_key_named_twice_has_its_last_value_changed_and_goes_from_both_places() {
        let twice = r#"{"a": 1, "b": {"c": 1}, "a": 2, "b": {"c": 3}}"#;
        let after = with(Some(twice), &[], "a", &json!(4)).unwrap();
        assert_eq!(after.trim_end(), r#"{"a": 1, "b": {"c": 1}, "a": 4, "b": {"c": 3}}"#);
        let after = with(Some(twice), &["b"], "c", &json!(4)).unwrap();
        assert_eq!(after.trim_end(), r#"{"a": 1, "b": {"c": 1}, "a": 2, "b": {"c": 4}}"#);
        let after = without(twice, &[], "a").unwrap();
        assert_eq!(after.trim_end(), r#"{"b": {"c": 1}, "b": {"c": 3}}"#);
    }

    #[test]
    fn a_key_is_the_same_however_its_letters_are_written() {
        let text = r#"{"caf\u00e9 \"x\"": {"\u0061": "}, \"b\": ]"}}"#;
        let after = with(Some(text), &["café \"x\""], "a", &json!(1)).unwrap();
        assert_eq!(after.trim_end(), r#"{"caf\u00e9 \"x\"": {"\u0061": 1}}"#);
    }

    #[test]
    fn what_is_no_settings_file_is_refused() {
        assert_eq!(with(Some("[]"), &["a"], "b", &json!(1)).unwrap_err(), "not a JSON object");
        assert!(with(Some("{"), &[], "b", &json!(1)).unwrap_err().starts_with("not JSON: "));
        assert!(without("{ // a remark\n}", &[], "b").unwrap_err().starts_with("not JSON: "));
        let wrong = with(Some(r#"{"a": {"b": []}}"#), &["a", "b"], "c", &json!(1));
        assert_eq!(wrong.unwrap_err(), "`a.b` is not an object");
    }
}
