// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `entries.settings` refuses, and the one form it takes.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Value, json};

use super::{PAGES_MAX, ROWS_MAX};
use crate::bundle::{Manifest, from_json, template};

fn page() -> Value {
    json!({"id": "general", "title": "General", "model": "prefs", "search": ["line length"],
    "rows": [
        {"kind": "heading", "id": "text", "title": "Text"},
        {"kind": "switch", "id": "wrap-lines", "label": "Wrap lines", "default": true},
        {"kind": "number", "id": "font-size", "label": "Text size",
         "min": 8, "max": 72, "step": 1, "default": 12},
        {"kind": "choice", "id": "order", "label": "Order", "detail": "How the list is sorted",
         "choices": [{"id": "name", "label": "Name"}, {"id": "date", "label": "Date"}],
         "default": "name"},
        {"kind": "text", "id": "sign", "label": "Signature", "max": 40, "default": ""},
        {"kind": "button", "id": "account", "label": "Account", "command": "account.sign-in"}
    ]})
}

fn read(change: impl FnOnce(&mut Value)) -> Result<Manifest, Vec<String>> {
    let mut manifest: Value =
        serde_json::from_str(&template("org.example.write", "Write", "Example", "MIT"))
            .expect("the template is JSON");
    manifest["entries"] = json!({"settings": [page()]});
    change(&mut manifest);
    from_json(&format!("{manifest:#}"))
        .map_err(|errors| errors.iter().map(ToString::to_string).collect())
}

#[track_caller]
fn refused(change: impl FnOnce(&mut Value), words: &str) {
    let errors = read(change).expect_err("the manifest is refused");
    assert!(errors.iter().any(|e| e.contains(words)), "{errors:?}");
    assert!(errors.iter().all(|e| e.len() < 400), "an error stays short: {errors:?}");
}

fn row(manifest: &mut Value, row: usize) -> &mut Value {
    &mut manifest["entries"]["settings"][0]["rows"][row]
}

#[test]
fn a_page_of_each_kind_of_row_is_read_with_its_words_in_other_languages() {
    let manifest = read(|m| {
        m["translations"] = json!({"de": {"settings": {
            "general": "Allgemein", "general:search": "Zeilenlänge, Umbruch",
            "general.order:detail": "Wie die Liste sortiert ist",
            "general.order.date": "Datum"}}});
        m["data"] = json!({"data": true, "skip_in_backup": ["index", "made/thumbnails"]});
    })
    .expect("the page is read");
    assert_eq!(manifest.entries.expect("entries").settings[0].rows.len(), 6);
    assert_eq!(manifest.data.skip_in_backup.len(), 2);
}

#[test]
fn more_pages_or_rows_than_an_app_has_are_refused() {
    let many = |count: usize| {
        (0..count)
            .map(|i| json!({"id": format!("p{i}"), "title": "P", "model": "prefs", "rows": []}))
            .collect::<Vec<_>>()
    };
    refused(|m| m["entries"]["settings"] = json!(many(1000)), "at most 8 settings pages");
    assert!(read(|m| m["entries"]["settings"] = json!(many(PAGES_MAX))).is_ok());
    let rows: Vec<Value> = (0..=ROWS_MAX)
        .map(|i| json!({"kind": "switch", "id": format!("s{i}"), "label": "S", "default": false}))
        .collect();
    refused(|m| m["entries"]["settings"][0]["rows"] = json!(rows), "at most 200 rows");
}

#[test]
fn a_text_of_a_megabyte_is_refused_in_a_short_error() {
    let long = "a".repeat(1 << 20);
    refused(|m| row(m, 1)["label"] = json!(long), "longer than 100 characters");
    refused(|m| m["entries"]["settings"][0]["title"] = json!(long), "longer than 40 characters");
    refused(
        |m| m["translations"] = json!({"de": {"settings": {"general": long}}}),
        "longer than 200 characters",
    );
    refused(|m| row(m, 1)["label"] = json!("Wrap\u{202e}senil"), "does not show");
}

#[test]
fn a_name_that_leads_out_of_the_app_s_own_file_is_refused() {
    for name in ["../prefs", "/etc/passwd", "a/b", "prefs.toml", "..", ""] {
        refused(|m| m["entries"]["settings"][0]["model"] = json!(name), "one word");
        refused(|m| row(m, 1)["id"] = json!(name), "one word");
    }
    for folder in ["..", "a/../..", "/var", "."] {
        assert!(
            read(|m| m["data"] = json!({"data": true, "skip_in_backup": [folder]})).is_err(),
            "{folder}"
        );
    }
    let folders: Vec<String> = (0..33).map(|i| format!("f{i}")).collect();
    refused(|m| m["data"] = json!({"data": true, "skip_in_backup": folders}), "at most 32 folders");
    refused(|m| m["data"] = json!({"skip_in_backup": ["index"]}), "data that the app keeps");
}

#[test]
fn a_page_named_after_one_of_the_system_s_is_refused() {
    for title in ["Firewall", "  permissions ", "AI  Assistants", "SIGN-IN"] {
        refused(|m| m["entries"]["settings"][0]["title"] = json!(title), "a page of the system");
    }
    refused(
        |m| m["translations"] = json!({"de": {"settings": {"general": "Firewall"}}}),
        "a page of the system",
    );
}

#[test]
fn facts_that_disagree_are_refused() {
    refused(|m| row(m, 2)["default"] = json!(100), "not between its min and its max");
    refused(|m| row(m, 2)["min"] = json!(72), "a min below its max");
    refused(|m| row(m, 2)["step"] = json!(0), "a step above 0");
    refused(|m| row(m, 2)["step"] = json!(65), "fits between them");
    refused(|m| row(m, 2)["max"] = json!(i64::MAX), "at most 9007199254740991");
    refused(|m| row(m, 2)["min"] = json!(i64::MIN), "at most 9007199254740991");
    refused(|m| row(m, 1)["id"] = json!("stored-version"), "has for itself");
    refused(|m| row(m, 1)["id"] = json!("dukui-marks"), "has for itself");
    refused(|m| row(m, 3)["default"] = json!("size"), "not one of its choices");
    refused(|m| row(m, 3)["choices"] = json!([]), "1 to 50 choices");
    refused(|m| row(m, 4)["max"] = json!(1_000_000), "max is 1 to 500");
    refused(|m| row(m, 4)["default"] = json!("a\nb"), "one line within its max");
    refused(|m| row(m, 5)["command"] = json!("rm -rf /"), "the command's ID");
    refused(|m| row(m, 2)["id"] = json!("wrap-lines"), "two rows wrap-lines");
    refused(
        |m| {
            let mut second = page();
            second["id"] = json!("more");
            second["title"] = json!("More");
            m["entries"]["settings"] = json!([page(), second]);
        },
        "on two rows",
    );
    refused(|m| row(m, 1)["kind"] = json!("canvas"), "canvas");
    refused(|m| row(m, 1)["html"] = json!("<b>"), "html");
    refused(
        |m| m["translations"] = json!({"de": {"settings": {"general.nothing": "Nichts"}}}),
        "names no text",
    );
}

#[test]
fn a_model_has_one_version_on_all_of_its_pages() {
    let second = |version: u32| json!({"id": "more", "title": "More", "model": "prefs", "version": version, "rows": []});
    let read = read(|m| m["entries"]["settings"][0]["version"] = json!(3)).expect("it is read");
    assert_eq!(read.entries.expect("entries").settings[0].version, 3);
    refused(|m| m["entries"]["settings"] = json!([page(), second(2)]), "prefs has one version");
    refused(|m| m["entries"]["settings"][0]["version"] = json!(0), "versions begin at 1");
}

#[test]
fn the_words_of_a_search_in_another_language_are_bounded_too() {
    let words = |count: usize| "a,".repeat(count);
    let search = |m: &mut Value, words: String| {
        m["translations"] = json!({"de": {"settings": {"general:search": words}}});
    };
    assert!(read(|m| search(m, words(20))).is_ok());
    refused(|m| search(m, words(21)), "at most 20 words");
}

#[test]
fn version_one_has_neither() {
    refused(|m| m["manifest_version"] = json!(1), "entries comes with manifest version 2");
    refused(
        |m| {
            m["manifest_version"] = json!(1);
            m.as_object_mut().expect("an object").remove("entries");
            m["data"] = json!({"data": true, "skip_in_backup": ["index"]});
        },
        "skip_in_backup comes with manifest version 2",
    );
}
