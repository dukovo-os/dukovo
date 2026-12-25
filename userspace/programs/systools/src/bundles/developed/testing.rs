// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders of apps to run from, for the tests of what checks and runs them.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::{folder, opened};
use crate::bundles::minisign::SecretKey;
use crate::bundles::protocol::Found;
use crate::bundles::registry::Place;
use crate::bundles::run::Sealed;
use crate::bundles::{MANIFEST, signed};

/// A key that is the same each time for the same `seed`.
pub(crate) fn key(seed: u8) -> SecretKey {
    SecretKey::generate(&[seed; 40]).unwrap()
}

/// The account the tests run as, whose their files are.
pub(crate) fn own_uid() -> u32 {
    sysapi::process::uid()
}

/// The manifest of the app the tests run, `org.example.notes`, with `more`
/// members after its own, each with a comma before it.
pub(crate) fn manifest(more: &str) -> String {
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    format!(
        r#"{{
  "manifest_version": 1,
  "id": "org.example.notes",
  "name": "Notes",
  "version": "1.2.0",
  "summary": "Keeps notes.",
  "publisher": {{ "name": "Example" }},
  "license": "MIT",
  "requires_os": "0.1.0",
  "architectures": ["{arch}"],
  "programs": {{ "notes": {{ "path": {{ "{arch}": "bin/notes" }} }} }}{more}
}}"#
    )
}

/// The folder of an app, signed; it goes with this.
pub(crate) struct App(PathBuf);

impl App {
    /// The app of [`manifest`], signed with `key`; `what` is the test's.
    pub(crate) fn new(what: &str, key: &SecretKey) -> App {
        App::with(what, key, &manifest(""))
    }

    /// The app whose manifest is `manifest`, signed with `key`.
    pub(crate) fn with(what: &str, key: &SecretKey, manifest: &str) -> App {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        // As it is opened: through no link.
        let within = fs::canonicalize(std::env::temp_dir()).unwrap();
        let path = within.join(format!("developed-{}-{count}-{what}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        for folder in ["", "bin", "data", "data/words"] {
            fs::create_dir(path.join(folder)).unwrap();
            fs::set_permissions(path.join(folder), Permissions::from_mode(0o755)).unwrap();
        }
        let app = App(path);
        for (name, text, mode) in [
            (MANIFEST, manifest, 0o644),
            ("bin/notes", "#!/bin/sh\n", 0o755),
            ("data/words/list.txt", "one two\n", 0o644),
        ] {
            fs::write(app.at(name), text).unwrap();
            fs::set_permissions(app.at(name), Permissions::from_mode(mode)).unwrap();
        }
        app.sign(key);
        app
    }

    /// Signs what the folder holds now with `key`.
    pub(crate) fn sign(&self, key: &SecretKey) {
        signed::sign_folder(&self.0, key, 1_793_000_000, "2026-10-26T00:00:00Z").unwrap();
        for entry in [dkv::sums::LIST, dkv::sums::SIGNATURE, dkv::sbom::SBOM] {
            fs::set_permissions(self.at(entry), Permissions::from_mode(0o644)).unwrap();
        }
    }

    pub(crate) fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    /// The path of `name` in it.
    pub(crate) fn at(&self, name: &str) -> PathBuf {
        if name.is_empty() { self.0.clone() } else { Path::new(&self.0).join(name) }
    }
}

/// What bundled finds of `app` now.
pub(crate) fn found(app: &App) -> Found {
    let folder = folder::open(app.path()).unwrap();
    let signed = folder::read_signed(&folder, own_uid()).unwrap();
    Found {
        place: Place::User(own_uid()),
        id: "org.example.notes.dev".into(),
        key: signed.key,
        list: signed.list,
        folder: "notes-dev".into(),
        name: "notes-dev".into(),
        developed: Some(app.path().into()),
    }
}

/// The folder of the app `found`, as its runner opens it.
pub(crate) fn opened(found: &Found) -> Result<Sealed, String> {
    opened::open(found, found.developed.as_deref().unwrap(), "/users/alex/applications")
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
