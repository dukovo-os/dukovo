// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of admin.toml (`userspace/schemas/admin.json`),
//! held to the reader here. A test that fails after a setting is added or
//! changed asks for the same in the schema.

use text_checks::Kind;
use text_checks::testing::{Schema, examples, expected_keys, hold, source};

use super::Settings;

#[test]
fn the_schema_of_admin_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("admin");
    for (table, header) in [
        ("", ""),
        ("sign-in", "[sign-in]\n"),
        ("console", "[console]\n"),
        ("terminal", "[terminal]\n"),
    ] {
        let why = toml::from_str::<Settings>(&format!("{header}zzz = 1")).map(drop);
        let why = why.expect_err("no such key").to_string();
        assert_eq!(schema.keys(table), expected_keys(&why), "`{table}`");
    }
}

#[test]
fn the_schema_of_admin_toml_is_held_to_its_reader() {
    let mut files = examples("admin.toml.5", |block| block.starts_with('['));
    files.push(source("defaults/admin.toml"));
    let read = |text: &str| Settings::parse(text).map(drop);
    hold(&Schema::of("admin"), Kind::Toml, &files, read, &[]);
}
