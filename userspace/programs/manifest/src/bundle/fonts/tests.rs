// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Value, json};

use crate::bundle::from_json;

/// The manifest of a bundle of fonts, changed by `change`.
fn made(change: impl Fn(&mut Value)) -> String {
    let text = crate::bundle::template("org.example.fonts", "Fonts", "P", "OFL-1.1");
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    manifest["manifest_version"] = json!(2);
    manifest["programs"] = json!({});
    manifest["commands"] = json!([]);
    manifest["permissions"] = json!({});
    manifest.as_object_mut().unwrap().remove("data");
    manifest["entries"] = json!({"fonts": {"folder": "fonts"}});
    change(&mut manifest);
    manifest.to_string()
}

fn refusals(change: impl Fn(&mut Value)) -> Vec<String> {
    let errors = from_json(&made(change)).err().unwrap_or_default();
    errors.into_iter().map(|error| error.message).collect()
}

#[test]
fn a_bundle_says_which_of_its_folders_holds_fonts() {
    assert_eq!(from_json(&made(|_| {})).unwrap().fonts(), Some("fonts"));
    let deeper = made(|m| m["entries"]["fonts"]["folder"] = json!("share/fonts"));
    assert_eq!(from_json(&deeper).unwrap().fonts(), Some("share/fonts"));
    let none = made(|m| m["entries"] = json!({}));
    assert_eq!(from_json(&none).unwrap().fonts(), None);
}

#[test]
fn the_folder_of_fonts_lies_in_the_bundle() {
    for folder in ["", ".", "..", "/system/settings", "../notes", "fonts/../..", "fonts//a"] {
        let refused = refusals(|m| m["entries"]["fonts"]["folder"] = json!(folder));
        assert!(!refused.is_empty(), "{folder}");
    }
    assert!(!refusals(|m| m["entries"]["fonts"] = json!({})).is_empty());
    assert!(!refusals(|m| m["entries"]["fonts"]["files"] = json!(["a.ttf"])).is_empty());
    assert!(!refusals(|m| m["entries"]["fonts"] = json!("fonts")).is_empty());
}

#[test]
fn a_bundle_of_fonts_runs_nothing_asks_for_nothing_and_offers_nothing() {
    let program = json!({"path": {"x86_64": "bin/a"}});
    let with = |field: &str, value: &Value| {
        let refused = refusals(|m| m[field] = value.clone());
        let named = |why: &String| why.contains("brings nothing else") && why.contains(field);
        assert!(refused.iter().any(named), "{field}: {refused:?}");
    };
    with("programs", &json!({ "a": program }));
    with("permissions", &json!({"network.outbound": {"need": "required", "why": "W."}}));
    with("data", &json!({"settings": true}));
    with("uses", &json!([{"interface": "org.example.a.b/1", "need": "optional"}]));
    for (field, value) in [
        ("commands", json!([{"name": "a", "program": "a", "runs_with": "sandbox"}])),
        ("services", json!([{"name": "a", "program": "a"}])),
    ] {
        let refused = refusals(|m| {
            m["programs"] = json!({ "a": program });
            m[field] = value.clone();
        });
        let named = |why: &String| why.contains(&["take ", field, " out"].concat());
        assert!(refused.iter().any(named), "{field}: {refused:?}");
    }
    let refused = refusals(|m| {
        let types = json!([{"type": "application/vnd.example.a", "words": "A", "endings": ["a"]}]);
        m["entries"]["types"] = types;
    });
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains("take types out"), "{refused:?}");
}

#[test]
fn an_error_names_the_line_of_what_is_too_much() {
    let text = made(|m| m["data"] = json!({"cache": true}));
    let value: Value = serde_json::from_str(&text).unwrap();
    let text = serde_json::to_string_pretty(&value).unwrap();
    let line = text.lines().position(|line| line.contains("\"data\"")).unwrap() + 1;
    let errors = from_json(&text).unwrap_err();
    assert_eq!(errors.iter().map(|e| e.line).collect::<Vec<_>>(), [Some(line)], "{errors:?}");
    assert!(!errors[0].message.contains('\n'));
}
