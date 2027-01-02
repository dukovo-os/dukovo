// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of metrics.toml
//! (`userspace/schemas/metrics.json`), held to the reader here. A test that fails
//! after a setting is added or changed asks for the same in the schema.

use std::collections::BTreeSet;

use text_checks::Kind;
use text_checks::testing::{Schema, examples, hold};

use super::{PROMETHEUS_KEYS, WARNINGS_KEYS, read_settings};

fn read(text: &str) -> Result<(), String> {
    let (_, wrong) = read_settings(text);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

#[test]
fn the_schema_of_metrics_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("metrics");
    let owned = |keys: &[&str]| keys.iter().map(|key| (*key).to_string()).collect::<BTreeSet<_>>();
    assert_eq!(schema.keys(""), owned(&["prometheus", "warnings"]));
    assert_eq!(schema.keys("prometheus"), owned(&PROMETHEUS_KEYS));
    assert_eq!(schema.keys("warnings"), owned(&WARNINGS_KEYS));
}

#[test]
fn the_schema_of_metrics_toml_is_held_to_its_reader() {
    let files = examples("metrics.toml.5", |block| block.starts_with('['));
    hold(&Schema::of("metrics"), Kind::Toml, &files, read, &[]);
}
