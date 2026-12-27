// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of shares.toml (`userspace/schemas/shares.json`),
//! held to the reader here. A test that fails after a setting is added or
//! changed asks for the same in the schema.

extern crate std;

use std::format;
use std::string::{String, ToString};
use std::vec::Vec;

use text_checks::Kind;
use text_checks::testing::{Difference, Schema, examples, expected_keys, hold};

use super::{File, from_toml};

fn read(text: &str) -> Result<(), String> {
    from_toml(text).map(drop).map_err(|why| why.to_string())
}

#[test]
fn the_schema_of_shares_is_held_to_their_reader() {
    let mut files: Vec<String> = examples("shares.toml.5", |block| block.starts_with("shares_"));
    files.push(
        "[[share]]\nname = \"a\"\nfolder = \"/a\"\nsmb = false\nnfs = [\"10.0.0.1\"]\n\
         nfs-sec = [\"krb5\"]\n[[share]]\nname = \"b\"\nfolder = \"/b\"\n"
            .into(),
    );
    hold(
        &Schema::of("shares"),
        Kind::Toml,
        &files,
        read,
        &[
            Difference {
                label: "other-word share[].nfs[]",
                why: "a schema cannot read a network's address",
            },
            Difference {
                label: "empty share[].nfs[]",
                why: "a schema cannot read a network's address",
            },
        ],
    );
}

#[test]
fn the_schema_of_shares_has_the_keys_of_their_reader() {
    let schema = Schema::of("shares");
    for (table, header) in [("", ""), ("share", "[[share]]\n")] {
        let text = format!("{header}zzz = 1\n");
        let why = toml::from_str::<File>(&text).err().expect("no such key").to_string();
        assert_eq!(schema.keys(table), expected_keys(&why), "{table}");
    }
}
