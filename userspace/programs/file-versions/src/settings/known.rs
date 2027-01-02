// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of snap.toml
//! (`userspace/schemas/snap.json`), held to the reader here. A test that fails
//! after a setting is added or changed asks for the same in the schema.

use text_checks::Kind;
use text_checks::testing::{Schema, examples, expected_keys, hold, source};

use super::{Settings, Written};

#[test]
fn the_schema_of_snap_toml_has_the_keys_the_reader_takes() {
    let why = toml::from_str::<Written>("zzz = 1").map(drop);
    let why = why.expect_err("no such key").to_string();
    assert_eq!(Schema::of("snap").keys(""), expected_keys(&why));
}

#[test]
fn the_schema_of_snap_toml_is_held_to_its_reader() {
    let mut files = examples("snap.toml.5", |block| {
        block.starts_with("places = ") || block.starts_with("hourly = ")
    });
    files.push(source("defaults/snap.toml"));
    let read = |text: &str| Settings::parse(text).map(drop);
    hold(&Schema::of("snap"), Kind::Toml, &files, read, &[]);
}
