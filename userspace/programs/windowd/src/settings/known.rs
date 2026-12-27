// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of windowd.json
//! (`userspace/schemas/windowd.json`), held to the reader here. A test that
//! fails after a setting is added or changed asks for the same in the
//! schema.

use std::collections::BTreeSet;

use settings_file::desktop::Whose;
use settings_file::windows::KEYS;
use text_checks::Kind;
use text_checks::testing::{Difference, Schema, examples, hold};

use super::Settings;

/// The schema does not say what a key is: one chord, in the words of
/// dukovo-global-shortcuts(7), which only the desktop reads.
const fn keys_alone(label: &'static str) -> Difference {
    Difference { label, why: "words that are no keys are not told by a pattern" }
}

const DIFFERENCES: &[Difference] = &[
    keys_alone("other-word global_shortcuts.*"),
    keys_alone("other-word keys.changed.*"),
    keys_alone("other-word keys.own[].keys"),
    Difference {
        label: "misspelled keys.changed.*",
        why: "the desktop's table has the IDs of what a key does",
    },
];

fn read(text: &str) -> Result<(), String> {
    let wrong = Settings::default().lay("windowd.json", text, Whose::System);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

#[test]
fn the_schema_of_windowd_json_has_the_keys_the_reader_takes() {
    let schema = Schema::of("windowd");
    let mut keys = BTreeSet::new();
    for name in schema.keys("") {
        let reader_takes_it_whole = KEYS.iter().any(|(key, _)| *key == name);
        if reader_takes_it_whole || name == "fixed" {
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
fn the_schema_of_windowd_json_is_held_to_its_reader() {
    let files: Vec<String> = examples("windowd.json.5", |block| block.starts_with(['{', '"']))
        .into_iter()
        .map(|block| if block.starts_with('"') { format!("{{{block}}}") } else { block })
        .chain([r#"{"fixed": ["look.theme", "screens"], "at_sign_in": ["editor", "notes.txt"],
            "locale": {"languages": ["en-US"], "formats": "de-DE", "measurement": "uk",
            "temperature": "celsius", "apps": {"org.example.chat": "fr"}},
            "tint": {"on": true, "warmth": 40, "from": "21:30", "to": "06:00"}}"#
            .to_string()])
        .collect();
    hold(&Schema::of("windowd"), Kind::Json, &files, read, DIFFERENCES);
}
