// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Builders for the catalog's tests: signed bundles that are only in
//! memory.

// The builders take the `json!` values that tests write where they call.
#![allow(clippy::needless_pass_by_value)]

use std::collections::BTreeMap;
use std::io;

use dkv::minisign::SecretKey;
use dkv::signed::SIGNED_BY;
use dkv::sums::{self, Entry};
use serde_json::{Value, json};

use super::{Catalog, From, Source};
use crate::who::AppKey;

/// The folders of the bundles, by folder and path.
#[derive(Default)]
pub(crate) struct Folders(pub(crate) BTreeMap<(String, String), Vec<u8>>);

/// A command of a manifest.
pub(super) fn command(id: &str) -> Value {
    json!({
        "id": id,
        "kind": "command",
        "owner": "model",
        "name": id.replace(['.', '-'], "_"),
        "description": "Does it.",
        "label": id.replace('.', "-"),
        "input_schema": object(json!({})),
        "output_schema": object(json!({"done": {"type": "boolean"}})),
        "risk": "change",
        "scriptable": true
    })
}

/// A query of a manifest.
pub(crate) fn query(id: &str, properties: Value) -> Value {
    let mut query = command(id);
    query["kind"] = "query".into();
    query["risk"] = "read".into();
    query["input_schema"] = object(properties);
    query
}

/// A schema of an object with `properties`.
pub(super) fn object(properties: Value) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
        "$defs": {"note-id": {"type": "string", "pattern": "^[0-9]{1,20}$"}}
    })
}

/// The manifest of the app `id`, named `name`, with the actions `list`.
pub(crate) fn manifest(id: &str, name: &str, list: Vec<Value>) -> Value {
    json!({
        "manifest_version": 2,
        "id": id,
        "name": name,
        "summary": "Keeps things",
        "version": "1.0",
        "publisher": {"name": "Example"},
        "license": "MIT",
        "requires_os": "1.0",
        "architectures": ["x86_64"],
        "programs": {"app": {"path": {"x86_64": "bin/app"}}},
        "permissions": {},
        "actions": {"ids": ["note-id"], "list": list}
    })
}

impl Folders {
    /// Puts the bundle of `manifest` and `files` in a folder, signed, and
    /// gives what bundled(8) would say of it.
    pub(crate) fn install(&mut self, manifest: &Value, files: &[(&str, &str)]) -> Source {
        let id = manifest["id"].as_str().unwrap().to_owned();
        let folder = format!("/applications/{id}");
        let secret = SecretKey::generate(&[7; 40]).unwrap();
        let text = manifest.to_string();
        let mut all = vec![(dkv::MANIFEST, text.as_str())];
        all.extend_from_slice(files);
        let mut entries: Vec<Entry> = all
            .iter()
            .map(|(path, text)| Entry {
                path: (*path).into(),
                sha256: sums::sha256(text.as_bytes()),
            })
            .collect();
        let list = sums::write(&mut entries);
        let signed_by = format!("{SIGNED_BY}{}", secret.public().encoded());
        let signature = secret.sign(list.as_bytes(), &signed_by, "timestamp:0").file();
        all.push((sums::LIST, &list));
        all.push((sums::SIGNATURE, &signature));
        for (path, text) in all {
            self.0.insert((folder.clone(), path.into()), text.into());
        }
        Source {
            id,
            version: manifest["version"].as_str().unwrap().into(),
            key: secret.public().encoded(),
            from: From::Other,
            folder,
        }
    }

    pub(super) fn open(&self) -> impl Fn(&str, &str, u64) -> io::Result<Vec<u8>> + '_ {
        |folder, path, most| {
            let found = self.0.get(&(folder.into(), path.into()));
            let bytes = found.ok_or(io::ErrorKind::NotFound)?;
            if bytes.len() as u64 > most {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            Ok(bytes.clone())
        }
    }

    /// The catalog of `sources`, for a person who reads `languages`.
    pub(super) fn read(&self, sources: &[Source], languages: &[&str]) -> Catalog {
        let languages: Vec<String> = languages.iter().map(|&l| l.into()).collect();
        Catalog::read(sources.to_vec(), &languages, &self.open())
    }
}

/// The key of the app `source` is of.
pub(super) fn key(source: &Source) -> AppKey {
    AppKey { id: source.id.clone(), key: source.key.clone() }
}
