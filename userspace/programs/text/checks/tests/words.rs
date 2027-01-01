// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words for the commonest mistakes, as golden files in `tests/words/`,
//! and a message in `text-checks.ftl` for everything a check can find.
//!
//! Each case of a `.words` file is a line `== KIND what it is`, the text of a
//! file, and one `-- ` line for each finding. A kind with `+schema` is held
//! to `words/schema.json`. In the text, `\t`, `\r` and `\u{…}` stand for the
//! characters that would not be seen. Run with `WORDS_BLESS=1` to write what
//! the checks say now, and read it before keeping it.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::Path;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use text_checks::{
    After, Fact, Findings, FixKind, Kind, MESSAGES, NotTidied, Schema, SchemaError, Severity, What,
    check,
};

fn bundle() -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(MESSAGES.to_string()).expect("text-checks.ftl");
    let mut bundle = FluentBundle::default();
    bundle.set_use_isolating(false);
    bundle.add_resource(resource).expect("each message once");
    bundle
}

fn say(bundle: &FluentBundle<FluentResource>, id: &str, facts: Vec<(&str, Fact<'_>)>) -> String {
    let message = bundle.get_message(id).unwrap_or_else(|| panic!("no message {id}"));
    let pattern = message.value().expect("a sentence");
    let mut args = FluentArgs::new();
    for (name, fact) in facts {
        match fact {
            Fact::Words(words) => args.set(name, FluentValue::from(words)),
            Fact::Number(number) => args.set(name, FluentValue::from(number)),
        }
    }
    let mut errors = Vec::new();
    let said = bundle.format_pattern(pattern, Some(&args), &mut errors).into_owned();
    assert!(errors.is_empty(), "{id}: {errors:?}");
    said
}

fn said(bundle: &FluentBundle<FluentResource>, findings: &Findings) -> String {
    let mut out = String::new();
    for finding in &findings.listed {
        let severity = match finding.severity {
            Severity::Mistake => "mistake",
            Severity::Advice => "advice",
            Severity::Note => "note",
        };
        let words = say(bundle, finding.what.id(), finding.what.facts());
        write!(out, "-- {severity}: {words}").expect("written");
        if let Some(fix) = &finding.fix {
            let button = say(bundle, fix.what.id(), fix.what.facts());
            write!(out, " [{button}]").expect("written");
        }
        out.push('\n');
    }
    out
}

/// The text of a case with its escapes read.
fn unescaped(text: &str) -> String {
    let mut out = text.replace("\\t", "\t").replace("\\r", "\r");
    while let Some(start) = out.find("\\u{") {
        let end = start + out[start..].find('}').expect("a closed escape");
        let code = u32::from_str_radix(&out[start + 3..end], 16).expect("a number");
        let character = char::from_u32(code).expect("a character");
        out.replace_range(start..=end, &character.to_string());
    }
    out
}

#[test]
fn the_words_for_common_mistakes_are_as_written() {
    let bundle = bundle();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/words");
    let schema = std::fs::read_to_string(folder.join("schema.json")).expect("the schema");
    let schema = Schema::from_json(&schema).expect("a schema");
    let bless = std::env::var_os("WORDS_BLESS").is_some();
    let mut cases = 0;
    for file in ["json", "toml", "yaml", "ini", "all", "schema"] {
        let path = folder.join(format!("{file}.words"));
        let golden = std::fs::read_to_string(&path).expect("a golden file");
        let (head, body) = golden.split_at(golden.find("== ").expect("a case"));
        let mut now = head.to_string();
        for case in body.split_inclusive('\n').fold(Vec::<String>::new(), |mut all, line| {
            match all.last_mut() {
                Some(case) if !line.starts_with("== ") => case.push_str(line),
                _ => all.push(line.to_string()),
            }
            all
        }) {
            cases += 1;
            let (title, rest) = case.split_once('\n').expect("a title");
            let kind = title.split(' ').nth(1).expect("a kind");
            let (kind, schema) = match kind.strip_suffix("+schema") {
                Some(kind) => (kind, Some(&schema)),
                None => (kind, None),
            };
            let written: String = rest
                .split_inclusive('\n')
                .take_while(|line| !line.starts_with("-- ") && line.trim_end() != "--")
                .collect();
            let kind = Kind::of(&format!("file.{kind}"), "");
            let findings = check(&unescaped(&written), kind, schema, &|| false);
            assert!(!findings.listed.is_empty(), "{title}: nothing found");
            write!(now, "{title}\n{written}{}\n", said(&bundle, &findings)).expect("written");
        }
        if bless {
            std::fs::write(&path, now.trim_end().to_string() + "\n").expect("blessed");
        } else {
            assert_eq!(now.trim_end(), golden.trim_end(), "{file}.words");
        }
    }
    assert!(cases >= 60, "{cases} cases");
}

#[test]
fn everything_that_is_said_has_a_message_and_every_message_is_used() {
    let bundle = bundle();
    let used = [What::IDS, FixKind::IDS, NotTidied::IDS, SchemaError::IDS, After::IDS].concat();
    for id in &used {
        assert!(bundle.get_message(id).is_some(), "no message {id}");
    }
    for line in MESSAGES.lines() {
        if let Some((id, _)) = line.split_once(" =")
            && id.starts_with(|c: char| c.is_ascii_lowercase())
        {
            assert!(used.contains(&id), "{id} says nothing that is found");
        }
    }
}

#[test]
fn a_schema_that_cannot_be_used_and_a_file_not_tidied_say_why() {
    let bundle = bundle();
    let refused = |json: &str| {
        let error = Schema::from_json(json).expect_err("refused");
        say(&bundle, error.id(), error.facts())
    };
    assert_eq!(
        refused("{\"$ref\": \"other.json\"}"),
        "This schema needs another one (“other.json”), and only one that stands alone can be used."
    );
    assert_eq!(
        refused("{\"$ref\": \"#/$defs/a\"}"),
        "This schema points to a part that it does not have (“#/$defs/a”)."
    );
    assert_eq!(refused("{"), "This schema cannot be read, since it is not written as JSON.");
    assert_eq!(
        say(&bundle, NotTidied::Selection.id(), Vec::new()),
        "Only part of a value is selected. Select all of it, or nothing to tidy up the whole file."
    );
}
