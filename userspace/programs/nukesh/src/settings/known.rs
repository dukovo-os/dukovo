// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of the shell's settings.toml
//! (`userspace/schemas/nukesh.json`), held to the reader here. A test that
//! fails after a setting is added or changed asks for the same in the
//! schema.

use std::collections::BTreeSet;

use text_checks::Kind;
use text_checks::testing::{Schema, examples, hold, source};

use super::{SECTIONS, Settings};

fn read(text: &str) -> Result<(), String> {
    let wrong = Settings::default().apply(text);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

#[test]
fn the_schema_of_settings_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("nukesh");
    let sections: BTreeSet<String> = SECTIONS.iter().map(|name| (*name).to_string()).collect();
    assert_eq!(schema.keys(""), sections);
    // The file as built names every key, and no other key is taken.
    let built: toml::Table = source("defaults/nukesh/settings.toml").parse().expect("TOML");
    for section in SECTIONS {
        let keys = built[*section].as_table().expect("a table").keys().cloned().collect();
        assert_eq!(schema.keys(section), keys, "[{section}]");
        for key in schema.keys(section) {
            let why = read(&format!("[{section}]\n{key} = []\n")).expect_err("no such value");
            assert!(!why.contains("no such"), "{why}");
        }
    }
}

#[test]
fn the_schema_of_settings_toml_is_held_to_its_reader() {
    let mut files = examples("settings.toml.5", |block| block.starts_with('['));
    files.push(source("defaults/nukesh/settings.toml"));
    hold(&Schema::of("nukesh"), Kind::Toml, &files, read, &[]);
}
