// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of service files
//! (`userspace/schemas/service.json`), held to the reader here. A test that fails after
//! a setting is added or changed asks for the same in the schema.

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

/// The service files the system comes with.
fn shipped() -> Vec<String> {
    let folder = format!("{}/../../defaults/spark/services", env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .expect("the service files")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    files.sort();
    files.iter().map(|path| std::fs::read_to_string(path).expect("a service file")).collect()
}

/// The manual's examples, which show tables of a file, below the settings
/// every file has.
fn of_the_manual() -> Vec<String> {
    let tables = |block: &str| {
        ["[stop]", "[backup]", "[container]", "start ="].iter().any(|t| block.starts_with(t))
    };
    let blocks = examples("service.toml.5", tables);
    blocks
        .into_iter()
        .map(|block| match block.as_str() {
            _ if block.starts_with("[container]") => format!(
                "service_version = 3\n\
                 permissions.network.listen = [8080]\npermissions.files.read = [\"/shared/www\"]\n{block}"
            ),
            _ if block.starts_with("[backup]") => format!("service_version = 1\nprogram = \"/a\"\n{block}"),
            _ => format!("service_version = 2\nprogram = \"/a\"\n{block}"),
        })
        .collect()
}

const DIFFERENCES: &[Difference] = &[
    Difference {
        label: "type-list limits",
        why: "serde reads a list as a table's settings in their order",
    },
    Difference { label: "empty timer.at[]", why: "a schema cannot read a crontab line's fields" },
    Difference {
        label: "other-word timer.at[]",
        why: "a schema cannot read a crontab line's fields",
    },
    Difference { label: "remove permissions*", why: CROSSED },
    Difference { label: "empty permissions*", why: CROSSED },
    Difference { label: "other-word permissions.files.read[]", why: CROSSED },
    Difference { label: "empty container.image", why: "a schema cannot read an image's reference" },
    Difference {
        label: "other-word container.image",
        why: "a schema cannot read an image's reference",
    },
    Difference { label: "empty container.publish[]", why: FORMS },
    Difference { label: "other-word container.publish[]", why: FORMS },
    Difference { label: "empty container.volumes[]", why: FORMS },
    Difference { label: "other-word container.volumes[]", why: FORMS },
];

/// A port or a place named in one table and listed in another, which a
/// schema cannot compare.
const CROSSED: &str = "a socket's or a container's port or place is held to `permissions`";

/// Podman's forms of a port and a mount.
const FORMS: &str = "a schema cannot read the forms of a published port or a mount";

#[test]
fn the_schema_of_service_files_is_held_to_their_reader() {
    let mut files = shipped();
    files.extend(of_the_manual());
    hold(&Schema::of("service"), Kind::Toml, &files, read, DIFFERENCES);
}

/// Each table of a service file, with what stands before a key of it.
const TABLES: &[(&str, &str)] = &[
    ("", ""),
    ("limits", "[limits]\n"),
    ("permissions", "[permissions]\n"),
    ("permissions.network", "[permissions.network]\n"),
    ("permissions.files", "[permissions.files]\n"),
    ("permissions.admin", "[permissions.admin]\n"),
    ("permissions.devices", "[permissions.devices]\n"),
    ("permissions.memory", "[permissions.memory]\n"),
    ("backup", "[backup]\n"),
    ("ready", "[ready]\n"),
    ("health", "[health]\n"),
    ("timer", "[timer]\n"),
    ("logs", "[logs]\n"),
    ("sockets", "[[sockets]]\n"),
    ("stop", "[stop]\n"),
    ("container", "[container]\n"),
];

#[test]
fn the_schema_of_service_files_has_the_keys_of_their_reader() {
    let schema = Schema::of("service");
    for (table, header) in TABLES {
        let text = format!("{header}zzz = 1\n");
        // The reader rewords what serde says, so serde is asked itself.
        let why = toml::from_str::<File>(&text).err().expect("a key there is not").to_string();
        let mut known = expected_keys(&why);
        assert!(!known.is_empty(), "{table}: {why}");
        // Read by hand, and named without the others.
        if *table == "permissions.memory" {
            known = [String::from("jit")].into();
        }
        assert_eq!(schema.keys(table), known, "{table}");
    }
}
