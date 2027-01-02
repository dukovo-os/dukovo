// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of tune.toml
//! (`userspace/schemas/tune.json`), held to the reader here. A test that fails
//! after a setting is added or changed asks for the same in the schema.

use text_checks::Kind;
use text_checks::testing::{Schema, expected_keys, hold};

use super::Chosen;

#[test]
fn the_schema_of_tune_toml_has_the_keys_the_reader_takes() {
    let why = toml::from_str::<Chosen>("zzz = 1").map(drop);
    let why = why.expect_err("no such key").to_string();
    assert_eq!(Schema::of("tune").keys(""), expected_keys(&why));
}

#[test]
fn the_schema_of_tune_toml_is_held_to_its_reader() {
    // tune(8) shows the keys in words: this is what `tune set` writes.
    let files = [Chosen { profile: Some("balanced".into()), saver_below: Some(30) }.text()];
    let read = |text: &str| Chosen::parse(text).map(drop);
    hold(&Schema::of("tune"), Kind::Toml, &files, read, &[]);
}
