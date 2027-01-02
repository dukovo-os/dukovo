// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app that asks is called, as the manifest in its folder says.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use manifest::bundle::{from_json, full_id};

/// The longest manifest that is read.
const MANIFEST_MAX: u64 = 1 << 20;

/// The name of the installed app with the bundle's ID `id`: the person's own,
/// whose home folder is `home`, before everyone's. An app that runs from its
/// developer's folder is in neither.
pub(crate) fn name(home: &str, id: &str) -> Option<String> {
    let own = Path::new(home).join("applications");
    [&*own, Path::new("/applications")].into_iter().find_map(|folder| name_in(folder, id))
}

fn name_in(folder: &Path, id: &str) -> Option<String> {
    let apps = fs::read_dir(folder).ok()?;
    apps.flatten().find_map(|app| {
        let mut text = String::new();
        let file = File::open(app.path().join("manifest.json")).ok()?;
        file.take(MANIFEST_MAX).read_to_string(&mut text).ok()?;
        let manifest = from_json(&text).ok()?;
        let its = full_id(&manifest.id.0, manifest.line.as_ref().map(|line| &*line.0));
        (its == id).then_some(manifest.name.0)
    })
}
