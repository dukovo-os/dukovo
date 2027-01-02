// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of blocking.toml
//! (`userspace/schemas/blocking.json`), held to authd's reader here. A test
//! that fails after a setting is added or changed asks for the same in the
//! schema.

use text_checks::Kind;
use text_checks::testing::{Schema, examples, expected_keys, hold, source};

use super::{RawSettings, Settings};

#[test]
fn the_schema_of_blocking_toml_has_the_keys_the_reader_takes() {
    let why = toml::from_str::<RawSettings>("zzz = 1").map(drop);
    let why = why.expect_err("no such key").to_string();
    assert_eq!(Schema::of("blocking").keys(""), expected_keys(&why));
}

#[test]
fn the_schema_of_blocking_toml_is_held_to_its_reader() {
    let mut files = examples("blocking.toml.5", |block| {
        block.starts_with("on = ") || block.starts_with("tries = ")
    });
    files.push(source("defaults/blocking.toml"));
    let read = |text: &str| Settings::parse(text).map(drop);
    hold(&Schema::of("blocking"), Kind::Toml, &files, read, &[]);
}
