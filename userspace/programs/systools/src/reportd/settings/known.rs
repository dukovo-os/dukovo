// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of report.toml
//! (`userspace/schemas/report.json`), held to the reader here. A test that fails
//! after a setting is added or changed asks for the same in the schema.

use text_checks::Kind;
use text_checks::testing::{Schema, examples, hold};

use super::Settings;

fn read(text: &str) -> Result<(), String> {
    let (_, wrong) = Settings::parse(text);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

#[test]
fn the_schema_of_report_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("report").keys("");
    for key in &schema {
        let why = read(&format!("{key} = 1\n")).expect_err("a number is no value of a key");
        assert!(!why.contains("is not a setting"), "{why}");
    }
    let manual = examples("report.toml.5", |block| block.starts_with("server = "));
    for line in manual.iter().flat_map(|block| block.lines()) {
        let key = line.split_once(" =").map_or(line, |(key, _)| key);
        assert!(schema.contains(key), "{key}");
    }
    assert_eq!(schema.len(), 4);
}

#[test]
fn the_schema_of_report_toml_is_held_to_its_reader() {
    let files = examples("report.toml.5", |block| block.starts_with("server = "));
    hold(&Schema::of("report"), Kind::Toml, &files, read, &[]);
}
