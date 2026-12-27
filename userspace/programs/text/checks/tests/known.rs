// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table of Dukovo's own settings files as it is in the tree
//! (`userspace/text/known.toml`), the schemas it names and the handbook's
//! page of them.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;
use text_checks::{Known, Schema};

fn tree(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").join(path)
}

fn read(path: &str) -> String {
    let path = tree(path);
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

fn known() -> Known {
    Known::from_toml(&read("text/known.toml")).unwrap_or_else(|why| panic!("{why}"))
}

fn schemas() -> BTreeSet<String> {
    let names = std::fs::read_dir(tree("schemas")).expect("userspace/schemas").map(|entry| {
        let name = entry.expect("an entry").file_name().into_string().expect("a name");
        name.strip_suffix(".json").expect("schemas alone").to_string()
    });
    names.collect()
}

#[test]
fn every_schema_of_the_table_is_in_the_tree_and_the_other_way_round() {
    let named = known().files().iter().filter_map(|file| file.schema.clone()).collect();
    assert_eq!(schemas(), named);
    for name in schemas() {
        let text = read(&format!("schemas/{name}.json"));
        Schema::from_json(&text).unwrap_or_else(|why| panic!("{name}: {why}"));
    }
}

#[test]
fn every_manual_page_of_the_table_is_in_the_tree() {
    for file in known().files() {
        let (page, section) = file.manual.split_once('(').expect("NAME(SECTION)");
        let section = section.strip_suffix(')').expect("NAME(SECTION)");
        assert!(tree(&format!("../docs/man/{page}.{section}.scd")).is_file(), "{}", file.manual);
    }
}

/// Says each key of `schema`, at `at`, that has no title or no description.
fn untold(schema: &Value, at: &str, out: &mut Vec<String>) {
    let Some(members) = schema.as_object() else { return };
    // A keyword the check does not look at would ask nothing, unsaid.
    for unread in ["format", "dependentSchemas", "dependencies", "unevaluatedProperties"] {
        if members.contains_key(unread) {
            out.push(format!("{at}: {unread}"));
        }
    }
    for (keyword, value) in members {
        let below: Vec<(String, &Value)> = match keyword.as_str() {
            "properties" => value.as_object().into_iter().flatten().fold(
                Vec::new(),
                |mut keys, (key, value)| {
                    keys.push((format!("{at}.{key}"), value));
                    keys
                },
            ),
            "additionalProperties" => vec![(format!("{at}.*"), value)],
            "items" => vec![(format!("{at}[]"), value)],
            _ => continue,
        };
        for (path, value) in below {
            let told = |name: &str| value[name].as_str().is_some_and(|text| !text.is_empty());
            if keyword == "properties" && !(told("title") && told("description")) {
                out.push(path.clone());
            }
            untold(value, &path, out);
        }
    }
}

#[test]
fn every_key_of_every_schema_has_a_title_and_a_description() {
    for name in schemas() {
        let schema: Value =
            serde_json::from_str(&read(&format!("schemas/{name}.json"))).expect("JSON");
        let mut out = Vec::new();
        untold(&schema, &name, &mut out);
        assert_eq!(out, [""; 0]);
    }
}

#[test]
fn the_handbook_has_every_file_of_the_table() {
    let page = read("../docs/handbook/src/settings-files.md");
    let rows: BTreeSet<(String, String)> = page
        .lines()
        .filter_map(|line| {
            let mut cells = line.strip_prefix("| `")?.split('|');
            let path = cells.next()?.trim().trim_end_matches('`').to_string();
            Some((path, cells.next()?.trim().to_string()))
        })
        .collect();
    let table: BTreeSet<(String, String)> =
        known().files().iter().map(|file| (file.path.clone(), file.manual.clone())).collect();
    assert_eq!(rows, table);
    assert!(read("../docs/handbook/src/SUMMARY.md").contains("](settings-files.md)"));
}
