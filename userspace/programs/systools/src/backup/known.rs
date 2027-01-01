// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of a backup destination's file
//! (`userspace/schemas/backup.json`), held to the reader here. A test that
//! fails after a setting is added or changed asks for the same in the
//! schema.

use text_checks::Kind;
use text_checks::testing::{Difference, Schema, examples, expected_keys, hold};

use super::{Destination, DestinationFile};

fn read(text: &str) -> Result<(), String> {
    Destination::parse("nas", text).map(drop)
}

/// The schema says how an address starts; the rest of it is the reader's.
const DIFFERENCES: &[Difference] = &[Difference {
    label: "other-word to",
    why: "an SSH or S3 address has parts a pattern does not tell",
}];

#[test]
fn the_schema_of_a_backup_destination_has_the_keys_the_reader_takes() {
    let why = toml::from_str::<DestinationFile>("to = \"/a\"\nzzz = 1").map(drop);
    let why = why.expect_err("no such key").to_string();
    assert_eq!(Schema::of("backup").keys(""), expected_keys(&why));
}

#[test]
fn the_schema_of_a_backup_destination_is_held_to_its_reader() {
    let mut files = examples("backup.toml.5", |block| block.starts_with("to = "));
    files.push(
        "to = \"/volumes/usb\"\nformat = \"restic\"\nevery = \"hand\"\nverify = \"never\"\n\
         daily = 0\nweekly = 0\nmonthly = 0\nplaces = [\"/users\"]\n"
            .into(),
    );
    hold(&Schema::of("backup"), Kind::Toml, &files, read, DIFFERENCES);
}
