// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A schema held against JSON, TOML and YAML: where its findings point, what
//! they offer, and that a hostile schema costs no more than a second.

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::time::{Duration, Instant};

use text_checks::{Fact, Kind, Schema, SchemaError, Severity, What, check};

const SERVICE: &str = r##"{
  "title": "A service",
  "type": "object",
  "required": ["command"],
  "additionalProperties": false,
  "properties": {
    "command": {"type": "string", "title": "Command", "description": "What is run.", "minLength": 1},
    "description": {"type": "string"},
    "restart": {"enum": ["always", "on-failure", "never"], "default": "never"},
    "delay": {"type": "integer", "minimum": 0, "maximum": 60},
    "since": {"type": "string"},
    "name": {"type": "string", "pattern": "^[a-z-]+$"},
    "listen": {"type": "array", "items": {"$ref": "#/$defs/port"}, "uniqueItems": true},
    "limits": {"$ref": "#limits"}
  },
  "$defs": {
    "port": {"anyOf": [{"type": "integer", "minimum": 1}, {"type": "string", "pattern": "^/"}]},
    "limits": {
      "$anchor": "limits",
      "type": "object",
      "properties": {"memory": {"type": "string", "description": "The most memory."}},
      "additionalProperties": false
    }
  }
}"##;

fn service() -> Schema {
    Schema::from_json(SERVICE).expect("a schema")
}

/// The findings of `text` as (message, the words marked).
fn found(kind: Kind, text: &str) -> Vec<(&'static str, &str)> {
    let findings = check(text, kind, Some(&service()), &|| false);
    findings.listed.into_iter().map(|f| (f.what.id(), &text[f.range])).collect()
}

/// `text` with the first finding's fix made.
fn mended(kind: Kind, text: &str) -> String {
    let findings = check(text, kind, Some(&service()), &|| false);
    let mut out = text.to_string();
    let fix = findings.listed.into_iter().find_map(|f| f.fix).expect("a fix");
    for (range, with) in fix.edits.into_iter().rev() {
        out.replace_range(range, &with);
    }
    out
}

#[test]
fn a_right_file_has_no_findings_in_any_of_the_three_formats() {
    let json = "{\"command\": \"web\", \"delay\": 5, \"listen\": [80, \"/s\"], \"limits\": {}}";
    let toml = "command = \"web\"\nlisten = [80]\n[limits]\nmemory = \"1G\"\n";
    let yaml = "command: web\nrestart: never\nlimits:\n  memory: 1G\n---\ncommand: two\n";
    assert_eq!(found(Kind::Json, json), []);
    assert_eq!(found(Kind::Toml, toml), []);
    assert_eq!(found(Kind::Yaml, yaml), []);
}

#[test]
fn a_finding_points_at_the_value_or_key_in_each_format() {
    let json = "{\"command\": \"w\", \"delay\": \"5\", \"other\": 1}";
    let expected = [("schema-wrong-type", "\"5\""), ("schema-key-unknown", "\"other\"")];
    assert_eq!(found(Kind::Json, json), expected);
    let toml = "command = \"w\"\ndelay = 90\n[limits]\nmemory = 1\n";
    let expected = [("schema-number-above", "90"), ("schema-wrong-type", "1")];
    assert_eq!(found(Kind::Toml, toml), expected);
    let yaml = "command: \"\"\ndelay: -1\nname: Web\nlisten: [1, 1]\n";
    let expected = [
        ("schema-too-short", "\"\""),
        ("schema-number-below", "-1"),
        ("schema-not-matching", "Web"),
        ("schema-item-twice", "1"),
    ];
    assert_eq!(found(Kind::Yaml, yaml), expected);
}

#[test]
fn a_missing_key_marks_the_table_that_lacks_it() {
    assert_eq!(found(Kind::Json, "{}"), [("schema-key-required", "{")]);
    assert_eq!(found(Kind::Toml, "delay = 1\n"), [("schema-key-required", "d")]);
}

#[test]
fn a_name_close_to_one_of_the_schema_says_it_and_can_be_mended() {
    for (kind, text, right) in [
        (
            Kind::Toml,
            "command = \"w\"\ndescripton = \"x\"\n",
            "command = \"w\"\ndescription = \"x\"\n",
        ),
        (Kind::Json, "{\"comand\": \"w\"}", "{\"command\": \"w\"}"),
        (Kind::Yaml, "command: w\nrestrat: never\n", "command: w\nrestart: never\n"),
        (
            Kind::Json,
            "{\"command\": \"w\", \"restart\": \"alway\"}",
            "{\"command\": \"w\", \"restart\": \"always\"}",
        ),
    ] {
        // A key that is missing under its wrong name is said beside it.
        assert_eq!(mended(kind, text), right);
    }
    let findings = check("comand = 1", Kind::Toml, Some(&service()), &|| false);
    let what = findings.listed.iter().map(|f| &f.what).find(|w| w.id().ends_with("misspelled"));
    let facts = what.map(What::facts);
    let expected = vec![("name", Fact::Words("comand")), ("meant", Fact::Words("command"))];
    assert_eq!(facts, Some(expected));
}

#[test]
fn a_toml_date_where_text_is_wanted_is_advice() {
    let findings =
        check("command = \"w\"\nsince = 2026-01-02\n", Kind::Toml, Some(&service()), &|| false);
    let [finding] = &findings.listed[..] else { panic!("{findings:?}") };
    assert_eq!((&finding.what, finding.severity), (&What::DateNotText, Severity::Advice));
}

#[test]
fn the_one_form_of_a_value_s_type_says_what_is_wrong_with_it() {
    let json = "{\"command\": \"w\", \"listen\": [0, \"x\", true]}";
    let expected = [
        ("schema-number-below", "0"),
        ("schema-not-matching", "\"x\""),
        ("schema-no-form-fits", "true"),
    ];
    assert_eq!(found(Kind::Json, json), expected);
}

#[test]
fn where_one_key_of_several_has_to_be_there_they_are_named() {
    let ids = |forms: &str, file: &str| {
        let schema = Schema::from_json(&format!("{{\"anyOf\": [{forms}]}}")).expect("a schema");
        let findings = check(file, Kind::Json, Some(&schema), &|| false);
        findings.listed.into_iter().map(|finding| finding.what).collect::<Vec<_>>()
    };
    let either = r#"{"required": ["program"]}, {"required": ["container"]}"#;
    let named = What::OneRequired { names: "program, container".into() };
    assert_eq!(ids(either, "{}"), [named]);
    assert_eq!(ids(either, "{\"container\": 1}"), []);
    // Another form than those is not said to be a missing key.
    assert_eq!(ids(either, "5"), []);
    let more = format!("{either}, {{\"required\": [\"a\", \"b\"]}}");
    assert_eq!(ids(&more, "{}"), [What::NoFormFits]);
}

#[test]
fn a_file_with_a_mistake_of_syntax_is_not_held_to_the_schema() {
    let ids: Vec<&str> = found(Kind::Json, "{\"delay\": }").iter().map(|f| f.0).collect();
    assert_eq!(ids, ["value-missing"]);
}

#[test]
fn a_schema_that_refers_outside_itself_or_is_too_large_or_deep_is_refused() {
    let refused = |json: &str| Schema::from_json(json).expect_err("refused");
    for outside in ["https://example.com/s.json", "other.json", "file:///etc/passwd"] {
        let json = format!("{{\"$ref\": \"{outside}\"}}");
        assert_eq!(refused(&json), SchemaError::ReferenceOutside(outside.into()));
    }
    assert_eq!(refused("{\"$ref\": \"#/a\"}"), SchemaError::ReferenceMissing("#/a".into()));
    assert_eq!(refused("{"), SchemaError::NotJson);
    let deep = format!("{}{}", "{\"not\":".repeat(70) + "1", "}".repeat(70));
    assert_eq!(refused(&deep), SchemaError::TooDeep);
    let large = format!("\"{}\"", "a".repeat(text_checks::SCHEMA_BYTES_MAX));
    assert_eq!(refused(&large), SchemaError::TooLarge);
    // A `$ref` in a value the schema lists is data.
    Schema::from_json("{\"const\": {\"$ref\": \"other.json\"}}").expect("a schema");
}

/// A schema whose references fork at each of `levels` steps.
fn forking(levels: usize) -> Schema {
    let mut defs = String::new();
    for level in 0..levels {
        let next = format!("{{\"$ref\":\"#/$defs/d{}\"}}", level + 1);
        defs.push_str(&format!("\"d{level}\":{{\"allOf\":[{next},{next}]}},"));
    }
    let json = format!(
        "{{\"$ref\":\"#/$defs/d0\",\"$defs\":{{{defs}\"d{levels}\":{{\"type\":\"string\"}}}}}}"
    );
    Schema::from_json(&json).expect("a schema")
}

#[test]
fn hostile_references_and_loops_end_at_once() {
    let start = Instant::now();
    let findings = check("1", Kind::Json, Some(&forking(40)), &|| false);
    assert_eq!(findings.listed.len(), 1);
    for looping in ["{\"$ref\":\"#\"}", "{\"allOf\":[{\"$ref\":\"#\"},{\"$ref\":\"#\"}]}"] {
        let schema = Schema::from_json(looping).expect("a schema");
        assert!(check("[[1]]", Kind::Json, Some(&schema), &|| false).listed.is_empty());
    }
    let slow = Schema::from_json("{\"properties\":{\"a\":{\"pattern\":\"(a|a)*(a|a)*b\"}}}");
    let text = format!("{{\"a\": \"{}\"}}", "a".repeat(100_000));
    check(&text, Kind::Json, Some(&slow.expect("a schema")), &|| false);
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn a_schema_that_takes_more_than_a_second_says_so() {
    // Every value of a long list against every one of a long `enum`.
    let allowed: Vec<String> = (0..20_000).map(|n| n.to_string()).collect();
    let schema = format!("{{\"items\": {{\"enum\": [{}]}}}}", allowed.join(","));
    let schema = Schema::from_json(&schema).expect("a schema");
    let text = format!("[{}]", vec!["19999"; 60_000].join(","));
    let start = Instant::now();
    let findings = check(&text, Kind::Json, Some(&schema), &|| false);
    let slow = findings.listed.iter().any(|f| f.what == What::SchemaTooSlow);
    assert!(slow || start.elapsed() < Duration::from_secs(1), "{findings:?}");
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

#[test]
fn a_check_with_a_schema_stops_when_told() {
    let asked = Cell::new(0);
    let text = format!("[{}1]", "1,".repeat(1 << 18));
    let schema = Schema::from_json("{\"items\": {\"type\": \"string\"}}").expect("a schema");
    let findings = check(&text, Kind::Json, Some(&schema), &|| {
        asked.set(asked.get() + 1);
        asked.get() > 30
    });
    assert!(findings.stopped);
}

#[test]
fn resting_on_a_key_gives_what_the_schema_says_of_it() {
    let schema = service();
    for (kind, text) in [
        (Kind::Json, "{\"command\": \"w\", \"limits\": {\"memory\": \"1G\"}}"),
        (Kind::Toml, "command = \"w\"\n[limits]\nmemory = \"1G\"\n"),
        (Kind::Yaml, "command: w\nlimits:\n  memory: 1G\n"),
    ] {
        let at = text.find("command").expect("the key") + 2;
        let about = schema.about(text, kind, at).expect("what command is");
        assert_eq!(about.title.as_deref(), Some("Command"));
        assert_eq!(about.description.as_deref(), Some("What is run."));
        assert_eq!(about.types, ["string"]);
        assert_eq!(&text[about.range], if kind == Kind::Json { "\"command\"" } else { "command" });
        let memory = text.find("1G").expect("the value");
        let about = schema.about(text, kind, memory).expect("what memory is");
        assert_eq!(about.name, "memory");
        assert_eq!(about.description.as_deref(), Some("The most memory."));
    }
    assert_eq!(schema.about("{\"nothing\": 1}", Kind::Json, 3), None);
}

/// The messages of the findings of `text` held to the schema `json`.
fn ids(kind: Kind, text: &str, json: &str) -> Vec<&'static str> {
    let schema = Schema::from_json(json).unwrap_or_else(|error| panic!("{error}: {json}"));
    let findings = check(text, kind, Some(&schema), &|| false);
    findings.listed.into_iter().map(|finding| finding.what.id()).collect()
}

#[test]
fn what_the_check_does_not_know_is_never_called_a_mistake() {
    for schema in [
        r#"{"format": "date"}"#,
        r#"{"unevaluatedProperties": false}"#,
        r#"{"dependentSchemas": {"a": false}}"#,
        r#"{"not": {"format": "date"}}"#,
        r#"{"not": {"allOf": [{"type": "string"}, {"pattern": "(?=x)"}]}}"#,
        r##"{"$ref": "#/$defs/a", "$defs": {"a": {"not": {"unevaluatedProperties": false}}}}"##,
        r#"{"oneOf": [{"format": "date"}, {"format": "time"}]}"#,
        r#"{"oneOf": [{"format": "date"}, {}]}"#,
        r#"{"if": {"format": "date"}, "then": false, "else": false}"#,
        r##"{"not": {"$ref": "#"}}"##,
        r#"{"propertyNames": {"format": "date"}}"#,
        r#"{"additionalProperties": false, "patternProperties": {"(?=a)": {}}}"#,
        r#"{"contains": false, "minContains": 0}"#,
        r#"{"pattern": "(?<!x)y"}"#,
        r#"{"x-own": 1, "deprecated": true}"#,
    ] {
        for text in ["\"x\"", "{\"a\": 1}", "[1]"] {
            assert_eq!(ids(Kind::Json, text, schema), [""; 0], "{schema} {text}");
        }
    }
    // What is known still counts beside what is not.
    let known = r#"{"not": {"type": "string"}, "format": "date"}"#;
    assert_eq!(ids(Kind::Json, "\"x\"", known), ["schema-forbidden"]);
    let forms = r#"{"oneOf": [{"type": "string"}, {"minLength": 1}, {"format": "date"}]}"#;
    assert_eq!(ids(Kind::Json, "\"x\"", forms), ["schema-several-forms-fit"]);
}

#[test]
fn a_reference_is_read_as_the_version_of_the_schema_has_it() {
    let beside = |version: &str| {
        let head = format!("https://json-schema.org/{version}/schema");
        format!(
            r##"{{"$schema": "{head}", "$ref": "#/$defs/a", "type": "string", "$defs": {{"a": {{}}}}}}"##
        )
    };
    assert_eq!(ids(Kind::Json, "1", &beside("draft-07")), [""; 0]);
    assert_eq!(ids(Kind::Json, "1", &beside("draft/2020-12")), ["schema-wrong-type"]);
    // By the schema's own name, and within a schema that has one of its own.
    let own = r#"{"$id": "https://a.example/s", "$ref": "https://a.example/s#/$defs/a",
        "$defs": {"a": {"type": "string"}}}"#;
    assert_eq!(ids(Kind::Json, "1", own), ["schema-wrong-type"]);
    let inner = r##"{"$ref": "#/$defs/a", "$defs": {
        "a": {"$id": "a", "$ref": "#/$defs/b", "$defs": {"b": {"type": "integer"}}},
        "b": {"type": "string"}}}"##;
    assert_eq!(ids(Kind::Json, "1", inner), [""; 0]);
}

#[test]
fn a_file_may_name_its_schema() {
    let schema = r#"{"properties": {"a": {}}, "additionalProperties": false}"#;
    assert_eq!(ids(Kind::Json, r#"{"$schema": "./a.json", "a": 1}"#, schema), [""; 0]);
    let inside = r#"{"additionalProperties": {"additionalProperties": false}}"#;
    let text = r#"{"b": {"$schema": 1}}"#;
    assert_eq!(ids(Kind::Json, text, inside), ["schema-key-unknown"]);
}

#[test]
fn values_that_only_the_program_can_tell_are_left_alone() {
    let schema = r#"{"properties": {"a": {"type": "integer"}}, "required": ["a"],
        "additionalProperties": false}"#;
    for text in ["a: !secret port\n", "a: !!int \"5\"\n", "base: &b {a: 1}\n"] {
        let expected: &[&str] = if text.starts_with("base") {
            &["schema-key-required", "schema-key-unknown"]
        } else {
            &[]
        };
        assert_eq!(ids(Kind::Yaml, text, schema), expected, "{text}");
    }
    // `<<` brings the keys of another object along.
    assert_eq!(ids(Kind::Yaml, "<<: {a: 1}\n", schema), [""; 0]);
    assert_eq!(ids(Kind::Yaml, "<<: {a: 1}\nb: 2\n", schema), ["schema-key-unknown"]);
}

#[test]
fn only_items_that_are_the_same_are_twice() {
    let unique = r#"{"properties": {"a": {"uniqueItems": true}}}"#;
    let long = "x".repeat(60);
    for (kind, text) in [
        (Kind::Json, format!("{{\"a\": [\"{long}1\", \"{long}2\"]}}")),
        (Kind::Json, r#"{"a": [{"b c": 1}, {"bc": 1}, "1", 1, ["1"], [1]]}"#.to_string()),
        (Kind::Toml, "a = [2026-01-01, 2026-01-02]\n".to_string()),
        (Kind::Yaml, "a: [!x 1, !x 1]\n".to_string()),
    ] {
        assert_eq!(ids(kind, &text, unique), [""; 0], "{text}");
    }
    for text in [r#"{"a": [{"b": 1, "c": 2}, {"c": 2.0, "b": 1}]}"#, r#"{"a": ["é", "\u00e9"]}"#] {
        assert_eq!(ids(Kind::Json, text, unique), ["schema-item-twice"], "{text}");
    }
}

#[test]
fn a_number_in_quotes_is_mended_by_taking_them_out_where_that_is_all() {
    assert_eq!(
        mended(Kind::Toml, "command = \"a\"\ndelay = \"30\"\n"),
        "command = \"a\"\ndelay = 30\n"
    );
    assert_eq!(mended(Kind::Yaml, "command: a\ndelay: '30'\n"), "command: a\ndelay: 30\n");
    for delay in ["\"soon\"", "\"030\"", "\"\"", "\"3 0\"", "\"-\""] {
        let text = format!("command = \"a\"\ndelay = {delay}\n");
        let findings = check(&text, Kind::Toml, Some(&service()), &|| false);
        assert!(findings.listed[0].fix.is_none(), "{delay}");
    }
}

#[test]
fn a_word_put_in_place_of_another_stays_text_in_yaml() {
    let schema = r#"{"properties": {"a": {"enum": ["true", "other"]}}}"#;
    let schema = Schema::from_json(schema).expect("a schema");
    let findings = check("a: tru\n", Kind::Yaml, Some(&schema), &|| false);
    let fix = findings.listed[0].fix.as_ref().expect("a fix");
    assert_eq!(fix.edits, [(3..6, "\"true\"".to_string())]);
}

#[test]
fn slow_expressions_and_long_lists_of_names_end_after_a_second() {
    let patterns: Vec<String> =
        (0..1000).map(|n| format!(r#"{{"pattern": "(a{{50}}){{40}}x{n}"}}"#)).collect();
    let patterns = format!("{{\"items\": {{\"allOf\": [{}]}}}}", patterns.join(","));
    let texts = format!("[{}\"b\"]", format!("\"{}\",", "a".repeat(60_000)).repeat(20));
    let names: Vec<String> =
        (0..30_000).map(|n| format!("\"abcdefghijklmnopqrstuvwxyzabcdefghij{n}\": {{}}")).collect();
    let names =
        format!("{{\"additionalProperties\": false, \"properties\": {{{}}}}}", names.join(","));
    let keys: Vec<String> =
        (0..190).map(|n| format!("\"bbcdefghijklmnopqrstuvwxyzabcqqqqqqhij{n}\": 1")).collect();
    let keys = format!("{{{}}}", keys.join(","));
    for (schema, text) in [(patterns, texts), (names, keys)] {
        let schema = Schema::from_json(&schema).expect("a schema");
        let start = Instant::now();
        let findings = check(&text, Kind::Json, Some(&schema), &|| false);
        // One expression alone may take a while in a build without
        // optimization.
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        assert!(findings.listed.iter().any(|finding| finding.what == What::SchemaTooSlow));
    }
}
