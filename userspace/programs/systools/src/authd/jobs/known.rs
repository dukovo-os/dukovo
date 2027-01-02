// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of jobs.toml (`userspace/schemas/jobs.json`),
//! held to authd's reader here. A test that fails after a setting is added
//! or changed asks for the same in the schema.

use text_checks::Kind;
use text_checks::testing::{Schema, expected_keys, hold};

use super::{Settings, default_in};

#[test]
fn the_schema_of_jobs_toml_has_the_keys_the_reader_takes() {
    let why = toml::from_str::<Settings>("keep_running = true\nzzz = 1").map(drop);
    let why = why.expect_err("no such key").to_string();
    assert_eq!(Schema::of("jobs").keys(""), expected_keys(&why));
}

#[test]
fn the_schema_of_jobs_toml_is_held_to_its_reader() {
    // No manual page shows the file: these are what the `server` preset
    // writes and its opposite.
    let files = ["keep_running = true\n".to_string(), "keep_running = false\n".to_string()];
    let read = |text: &str| default_in(text).map(drop);
    hold(&Schema::of("jobs"), Kind::Toml, &files, read, &[]);
}
