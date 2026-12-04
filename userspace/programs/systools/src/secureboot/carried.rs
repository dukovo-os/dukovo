// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a release carries for Secure Boot in `/system/boot/secure-boot`
//! (ADR 0967): Microsoft's public certificates and signed updates of db
//! and dbx in `microsoft/`, which `ob` fetches from Microsoft's
//! `secureboot_objects` at a pinned commit and lists in `manifest.json`
//! with each file's SHA-256, and Dukovo's own signed updates in
//! `updates/`. A file is read only after its SHA-256 agrees with the
//! manifest, so a file that changed on the disk since the release was
//! written is refused by name.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::payload::Payload;
use super::vars::Key;
use crate::sysupdate::esp_slot::sha256_of;

/// The manifest's name in `microsoft/`.
pub const MANIFEST: &str = "manifest.json";

/// The newest manifest format this program reads.
const FORMAT: u32 = 1;

/// What a file of the manifest is.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A public certificate, in DER.
    Certificate,
    /// A signed write of a key variable.
    Update,
}

/// One file of the manifest.
#[derive(Clone, Debug, Deserialize)]
pub struct Listed {
    /// Its name in `microsoft/`.
    pub name: String,
    /// The SHA-256 of its bytes, in lowercase hexadecimal.
    pub sha256: String,
    /// What it is.
    pub kind: Kind,
    /// The variable it belongs to: `kek`, `db` or `dbx`.
    pub variable: String,
    /// For an update, the day of the repository's last change to it,
    /// which is the date of the revocation list `status` names.
    pub date: Option<String>,
}

impl Listed {
    /// The variable the file belongs to.
    fn key(&self) -> Option<Key> {
        match self.variable.as_str() {
            "kek" => Some(Key::Kek),
            "db" => Some(Key::Db),
            "dbx" => Some(Key::Dbx),
            _ => None,
        }
    }
}

/// `manifest.json`: where the files are from and what each is.
#[derive(Debug, Deserialize)]
pub struct Manifest {
    /// The manifest's format, 1.
    pub format: u32,
    /// The repository the files are from.
    pub source: String,
    /// The commit of it that `ob` took them at.
    pub commit: String,
    /// The files, in the order `ob` wrote them.
    pub files: Vec<Listed>,
}

/// A release's Secure Boot files, as `microsoft/` and `updates/` hold them.
#[derive(Debug)]
pub struct Carried {
    /// What `manifest.json` says.
    pub manifest: Manifest,
    microsoft: PathBuf,
    updates: PathBuf,
}

impl Carried {
    /// Reads the manifest of `dir`, the folder that holds `microsoft/` and
    /// `updates/`. `Ok(None)` for a system that carries none.
    ///
    /// # Errors
    ///
    /// The reason, when the manifest is there and cannot be read.
    pub fn read(dir: &Path) -> Result<Option<Carried>, String> {
        let microsoft = dir.join("microsoft");
        let path = microsoft.join(MANIFEST);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(format!("{}: {err}", path.display())),
        };
        let manifest: Manifest =
            serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
        if manifest.format != FORMAT {
            return Err(format!(
                "{} is in format {}, which this version of secureboot does not read",
                path.display(),
                manifest.format
            ));
        }
        if let Some(bad) = manifest.files.iter().find(|file| file.key().is_none()) {
            return Err(format!(
                "{} names the variable {} of {}",
                path.display(),
                bad.variable,
                bad.name
            ));
        }
        Ok(Some(Carried { manifest, microsoft, updates: dir.join("updates") }))
    }

    /// The bytes of `file`, checked against the manifest's SHA-256.
    ///
    /// # Errors
    ///
    /// The reason, when the file cannot be read or is not the one listed.
    pub fn bytes(&self, file: &Listed) -> Result<Vec<u8>, String> {
        let path = self.microsoft.join(&file.name);
        let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        if sha256_of(&bytes) != file.sha256 {
            return Err(format!(
                "{} is not the file the manifest lists (its SHA-256 differs)",
                path.display()
            ));
        }
        Ok(bytes)
    }

    /// The listed certificate `name`.
    ///
    /// # Errors
    ///
    /// The reason, when the manifest does not list it or it is refused.
    pub fn certificate(&self, name: &str) -> Result<Vec<u8>, String> {
        let file = self
            .manifest
            .files
            .iter()
            .find(|file| file.kind == Kind::Certificate && file.name == name)
            .ok_or_else(|| format!("the manifest lists no certificate {name}"))?;
        self.bytes(file)
    }

    /// Microsoft's updates of `key`, each read and checked.
    ///
    /// # Errors
    ///
    /// The reason, when an update is refused or does not read as a signed
    /// write.
    pub fn updates_of(&self, key: Key) -> Result<Vec<Payload>, String> {
        self.manifest
            .files
            .iter()
            .filter(|file| file.kind == Kind::Update && file.key() == Some(key))
            .map(|file| Payload::parse(&file.name, self.bytes(file)?, file.date.clone()))
            .collect()
    }

    /// Dukovo's own signed updates of dbx: the files of `updates/` whose
    /// names start `dbx-`. The firmware checks their signature when it takes
    /// one.
    ///
    /// # Errors
    ///
    /// The reason, when the folder cannot be read or a file in it does not
    /// read as a signed write. A system with no `updates/` has none.
    pub fn own_dbx_updates(&self) -> Result<Vec<Payload>, String> {
        let entries = match std::fs::read_dir(&self.updates) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(format!("{}: {err}", self.updates.display())),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| format!("{}: {err}", self.updates.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("dbx-") {
                continue;
            }
            let bytes = std::fs::read(entry.path())
                .map_err(|err| format!("{}: {err}", entry.path().display()))?;
            found.push(Payload::parse(&name, bytes, None)?);
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    /// Every revocation list a release carries: Microsoft's and Dukovo's.
    ///
    /// # Errors
    ///
    /// As [`Carried::updates_of`] and [`Carried::own_dbx_updates`].
    pub fn revocation_lists(&self) -> Result<Vec<Payload>, String> {
        let mut lists = self.updates_of(Key::Dbx)?;
        lists.extend(self.own_dbx_updates()?);
        Ok(lists)
    }
}

#[cfg(test)]
mod tests;
