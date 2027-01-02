// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of updates.toml
//! (`userspace/schemas/updates.json`), held to the reader here. A test that
//! fails after a setting is added or changed asks for the same in the
//! schema.

use text_checks::Kind;
use text_checks::testing::{Schema, examples, expected_keys, hold};

use super::{Settings, SettingsFile};

#[test]
fn the_schema_of_updates_is_held_to_their_reader() {
    let mut files = examples("updates.toml.5", |block| {
        !block.starts_with('#') && !block.starts_with("sysupdate")
    });
    files.push(
        "channel = \"nightly\"\nserver = \"http://mirror.lan/system\"\ncheck = \"download\"\n\
         apps = \"notify\"\nmetered = \"wait\"\n[hold]\nsystem = \"2026.3.1\"\nfirmware = \"2\"\n"
            .into(),
    );
    hold(&Schema::of("updates"), Kind::Toml, &files, |text| Settings::parse(text).map(drop), &[]);
}

#[test]
fn the_schema_of_updates_has_the_keys_of_their_reader() {
    let schema = Schema::of("updates");
    for (table, header) in [("", ""), ("hold", "[hold]\n")] {
        let text = format!("{header}zzz = 1\n");
        let why = toml::from_str::<SettingsFile>(&text).err().expect("no such key").to_string();
        assert_eq!(schema.keys(table), expected_keys(&why), "{table}");
    }
}
