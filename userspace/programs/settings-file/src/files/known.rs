// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of files.json
//! (`userspace/schemas/files.json`), held to the reader here. A test that
//! fails after a setting is added or changed asks for the same in the
//! schema.

use std::collections::BTreeSet;

use text_checks::Kind;
use text_checks::testing::{Difference, Schema, examples, hold};

use super::{Files, KEYS};
use crate::laid::Whose;

fn read(text: &str) -> Result<(), String> {
    let wrong = Files::default().lay("files.json", text, Whose::System);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

/// Atlas passes over a name it does not know in an entry of these lists,
/// without a word; the editor says it, as it may be a name misspelled.
const fn passed_over(label: &'static str) -> Difference {
    Difference { label, why: "the reader passes over the name in silence" }
}

const DIFFERENCES: &[Difference] = &[
    passed_over("unknown search.kept[]"),
    passed_over("unknown sidebar.favorites[]"),
    passed_over("misspelled sidebar.favorites[].name"),
];

#[test]
fn the_schema_of_files_json_has_the_keys_the_reader_takes() {
    let schema = Schema::of("files");
    let mut keys = BTreeSet::new();
    for name in schema.keys("") {
        if KEYS.iter().any(|(key, _)| *key == name) || name == "fixed" {
            keys.insert(name);
        } else {
            keys.extend(schema.keys(&name).iter().map(|within| format!("{name}.{within}")));
        }
    }
    let mut reader: BTreeSet<String> = KEYS.iter().map(|(key, _)| (*key).to_string()).collect();
    // `fixed` is the system file's list of the others, and no setting.
    reader.insert("fixed".into());
    assert_eq!(keys, reader);
}

#[test]
fn the_schema_of_files_json_is_held_to_its_reader() {
    let files = examples("files.json.5", |block| block.starts_with('{'));
    hold(&Schema::of("files"), Kind::Json, &files, read, DIFFERENCES);
}
