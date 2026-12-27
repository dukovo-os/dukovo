// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of logforward.toml
//! (`userspace/schemas/logforward.json`), held to the reader here. A test
//! that fails after a setting is added or changed asks for the same in the
//! schema.

use std::collections::BTreeSet;

use text_checks::Kind;
use text_checks::testing::{Difference, Schema, examples, hold};

use super::{KEYS, read_settings};

fn read(text: &str) -> Result<(), String> {
    let (_, wrong) = read_settings(text);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

const DIFFERENCES: &[Difference] = &[Difference {
    label: "other-word destination[].address",
    why: "the reader takes a name with no port as it is written and looks it up when it connects",
}];

#[test]
fn the_schema_of_logforward_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("logforward");
    assert_eq!(schema.keys(""), BTreeSet::from(["destination".to_string()]));
    let keys: BTreeSet<String> = KEYS.iter().map(|key| (*key).to_string()).collect();
    assert_eq!(schema.keys("destination"), keys);
}

#[test]
fn the_schema_of_logforward_toml_is_held_to_its_reader() {
    let files = examples("logforward.toml.5", |block| block.starts_with('['));
    hold(&Schema::of("logforward"), Kind::Toml, &files, read, DIFFERENCES);
}
