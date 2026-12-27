// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of session.toml
//! (`userspace/schemas/session.json`), held to the reader here. The reader
//! lists no keys of its own, so the manual page's list stands for them. A
//! test that fails after a setting is added or changed asks for the same in
//! the schema.

use std::collections::BTreeSet;

use text_checks::Kind;
use text_checks::testing::{Schema, examples, hold, source};

use super::Settings;

fn read(text: &str) -> Result<(), String> {
    let (_, wrong) = Settings::of(text, "", "");
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

#[test]
fn the_schema_of_session_toml_is_held_to_its_reader() {
    let mut files = examples("session.toml.5", |block| !block.starts_with("elevate"));
    files.push(
        "power-mode = \"anyone\"\nscreen-off = 0\nscreen-off-on-battery = 5\n\
         auto-sign-in = \"ada\"\nsleep-on-battery = 1\nlid-close-on-battery = \"nothing\"\n\
         power-button = \"sleep\"\nbattery-critical = 3\nbattery-critical-does = \"sleep\"\n"
            .into(),
    );
    hold(&Schema::of("session"), Kind::Toml, &files, read, &[]);
}

#[test]
fn the_schema_of_session_toml_has_the_keys_of_its_manual() {
    let manual: BTreeSet<String> = source("../docs/man/session.toml.5.scd")
        .lines()
        .filter_map(|line| line.strip_prefix('*')?.split_once(" =*"))
        .map(|(key, _)| key.to_string())
        .collect();
    let schema = Schema::of("session").keys("");
    assert_eq!(schema, manual);
    for key in schema {
        let why = read(&format!("{key} = []\n")).expect_err("a list is no value of a key");
        assert!(!why.contains("no such key"), "{why}");
    }
}
