// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of bundle.toml (`userspace/schemas/bundle.json`),
//! held to the reader here. A test that fails after a key is added or
//! changed asks for the same in the schema.

use std::collections::BTreeSet;

use manifest::bundle::permissions;
use text_checks::Kind;
use text_checks::testing::{Schema, examples, hold};

use super::{
    ADDED_LAUNCHERS_KEYS, APP_KEYS, Bundle, COMMAND_KEYS, DATA_KEYS, FILES_KEYS, FONTS_KEYS, KEYS,
    PAGE_KEYS, PUBLISH_KEYS, SERVICE_KEYS,
};

fn read(text: &str) -> Result<(), String> {
    Bundle::parse(text).map(drop).map_err(|problem| problem.message)
}

#[test]
fn the_schema_of_bundle_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("bundle");
    let owned = |keys: &[&str]| keys.iter().map(|key| (*key).to_string()).collect::<BTreeSet<_>>();
    assert_eq!(schema.keys(""), owned(KEYS));
    assert_eq!(schema.keys("app"), owned(APP_KEYS));
    assert_eq!(schema.keys("publish"), owned(PUBLISH_KEYS));
    assert_eq!(schema.keys("data"), owned(DATA_KEYS));
    assert_eq!(schema.keys("files"), owned(FILES_KEYS));
    assert_eq!(schema.keys("fonts"), owned(FONTS_KEYS));
    assert_eq!(schema.keys("settings"), owned(PAGE_KEYS));
    assert_eq!(schema.keys("service"), owned(SERVICE_KEYS));
    assert_eq!(schema.keys("added_launchers"), owned(ADDED_LAUNCHERS_KEYS));
    let actions = toml::from_str::<dkv::actions::Declared>("zzz = 1").map(drop);
    let actions = actions.expect_err("no such key").to_string();
    assert_eq!(schema.keys("actions"), text_checks::testing::expected_keys(&actions));
    assert_eq!(COMMAND_KEYS, ["runs_with"]);
    // Each permission this release defines, a dotted one whole or in the
    // table of its first part.
    let defined = permissions::LIST.iter().filter(|p| p.reserved_until.is_none());
    let names = defined.flat_map(|p| [p.name, p.name.split('.').next().unwrap_or(p.name)]);
    let names: BTreeSet<String> = names.map(str::to_string).collect();
    assert_eq!(schema.keys("permissions"), names);
}

#[test]
fn the_schema_of_bundle_toml_is_held_to_its_reader() {
    let mut files = examples("bundle.toml.5", |block| block.starts_with("id = "));
    files.push(
        "id = \"org.example.tool\"\nname = \"Tool\"\nicon = \"icon.svg\"\nsdk = \"1.1\"\n\
         kind = \"command\"\nsummary = \"Does a thing.\"\n\n[permissions]\n\
         \"network.listen\" = { why = \"Serves a page.\", ports = [8080] }\n\n[data]\n\
         settings = true\ncache = false\n\n[commands]\ntool = { runs_with = \"your-access\" }\n\n\
         [files]\nfolders = [\"sounds\"]\n\n[actions]\ndescription = \"Does a thing.\"\n\
         kinds = [\"editor\"]\n"
            .into(),
    );
    files.push(
        "id = \"org.example.daemon\"\nname = \"Daemon\"\nicon = \"applications-system\"\n\
         sdk = \"1.1\"\nkind = \"service\"\n\n[service]\nrestart = \"always\"\n"
            .into(),
    );
    files.push(
        "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"icon.svg\"\nsdk = \"1.1\"\n\n\
         [app]\nterminal = true\n\n[publish]\nto = \"../site/notes\"\n\
         address = \"https://alex.example.org/notes/\"\nkey = \"RWS4kT9e2FqaQbVf\"\npage = false\n"
            .into(),
    );
    files.push(
        "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\nsdk = \"1.1\"\n\
         version = \"1.0.0\"\n\n[fonts]\nfolder = \"fonts\"\n"
            .into(),
    );
    files.push(
        "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"icon.svg\"\nsdk = \"1.1\"\n\n\
         [[settings]]\nid = \"general\"\ntitle = \"General\"\nicon = \"text-editor\"\n\
         model = \"prefs\"\nkeys = [\"# Reading\", \"zoom\"]\nsteps = { zoom = 0.25 }\n\
         search = [\"size\"]\n"
            .into(),
    );
    hold(&Schema::of("bundle"), Kind::Toml, &files, read, &[]);
}
