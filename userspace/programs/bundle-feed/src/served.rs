// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a feed's files are read from, and the folder they may be put in.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};

use tuf::Url;
use tuf::fetch::{self, Error};

use crate::Made;

/// A place a feed is served from.
pub trait Served {
    /// The file at `path`, under the feed's address, of at most `most`
    /// bytes; none when it is not there.
    ///
    /// # Errors
    ///
    /// If it cannot be read, or is longer.
    fn read(&self, path: &str, most: u64) -> Result<Option<Vec<u8>>, String>;
}

/// A folder whose files are what is served.
pub struct Folder<'a>(pub &'a Path);

impl Folder<'_> {
    fn at(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.0.to_path_buf(), |folder, part| folder.join(part))
    }

    /// Puts the files of `made` in the folder, in their order, each there
    /// whole or not at all, and then removes the files of the feed that need
    /// not stay ([`is_a_feeds`]). Every other file is left as it is.
    ///
    /// # Errors
    ///
    /// If a file cannot be written or removed.
    pub fn take(&self, made: &Made) -> Result<(), String> {
        for (path, bytes) in &made.put {
            let file = self.at(path);
            write_whole(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        for folder in ["metadata", "targets/bundles"] {
            let at = self.at(folder);
            let failed = |e: std::io::Error| format!("{}: {e}", at.display());
            for entry in fs::read_dir(&at).into_iter().flatten() {
                let Ok(name) = entry.map_err(failed)?.file_name().into_string() else { continue };
                let path = format!("{folder}/{name}");
                if is_a_feeds(&path) && !made.keep.contains(&path) {
                    fs::remove_file(at.join(name)).map_err(failed)?;
                }
            }
        }
        Ok(())
    }
}

/// Writes `file` with `bytes`: beside it first, and then in its place, so
/// that a web server that reads it finds it whole.
fn write_whole(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let beside = file.with_extension("partial");
    let mut new = File::create(&beside)?;
    let written = new.write_all(bytes).and_then(|()| new.sync_all());
    drop(new);
    if let Err(e) = written.and_then(|()| fs::rename(&beside, file)) {
        // The first failure is what is told, whether or not this works.
        let _ = fs::remove_file(&beside);
        return Err(e);
    }
    Ok(())
}

/// Whether `path`, under a feed's address, is named as only a feed's own
/// snapshot, targets and bundles are, which a later feed takes the place of.
/// Its roots all stay.
#[must_use]
pub fn is_a_feeds(path: &str) -> bool {
    if let Some(name) = path.strip_prefix("metadata/") {
        let version = [".snapshot.json", ".targets.json"].iter().find_map(|e| name.strip_suffix(e));
        return version.is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()));
    }
    let Some((hash, name)) = path.strip_prefix("targets/bundles/").and_then(|n| n.split_once('.'))
    else {
        return false;
    };
    hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && name.ends_with(&format!(".{}", dkv::EXTENSION))
}

impl Served for Folder<'_> {
    fn read(&self, path: &str, most: u64) -> Result<Option<Vec<u8>>, String> {
        let file = self.at(path);
        let failed = |e: std::io::Error| format!("{}: {e}", file.display());
        let opened = match File::open(&file) {
            Ok(opened) => opened,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(failed(e)),
        };
        let mut bytes = Vec::new();
        opened.take(most.saturating_add(1)).read_to_end(&mut bytes).map_err(failed)?;
        if bytes.len() as u64 > most {
            return Err(format!("{}: longer than the {most} bytes it may be", file.display()));
        }
        Ok(Some(bytes))
    }
}

/// An address, `https`, `http` or `file`.
pub struct Address(Url);

impl Address {
    /// The feed at `address`, with or without the `/` at its end.
    ///
    /// # Errors
    ///
    /// If it is not an address.
    pub fn new(address: &str) -> Result<Address, String> {
        let ended = if address.ends_with('/') { address.into() } else { format!("{address}/") };
        Url::parse(&ended).map(Address).map_err(|e| format!("{address}: {e}"))
    }

    /// The address itself, with the `/` at its end.
    #[must_use]
    pub fn url(&self) -> &Url {
        &self.0
    }
}

impl Served for Address {
    fn read(&self, path: &str, most: u64) -> Result<Option<Vec<u8>>, String> {
        let url = self.0.resolve(path).map_err(|e| format!("{path}: {e}"))?;
        match fetch::fetch(&url, most) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(Error::NotFound) => Ok(None),
            Err(e) => Err(format!("{url}: {e}")),
        }
    }
}

/// Files in memory, by their paths, as when a feed that was made is checked
/// before it is put anywhere.
impl Served for BTreeMap<String, Vec<u8>> {
    fn read(&self, path: &str, _most: u64) -> Result<Option<Vec<u8>>, String> {
        Ok(self.get(path).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_feed_replaces_is_a_feeds() {
        let hash = "0a".repeat(32);
        for path in [
            "metadata/1798082869.snapshot.json".to_string(),
            "metadata/7.targets.json".to_string(),
            format!("targets/bundles/{hash}.org.example.notes-1.0.dkv"),
        ] {
            assert!(is_a_feeds(&path), "{path}");
        }
        for path in [
            "metadata/1.root.json",
            "metadata/timestamp.json",
            "metadata/.snapshot.json",
            "metadata/old/7.targets.json",
            "targets/bundles/notes-1.0.dkv",
            "targets/bundles/0a0a.notes-1.0.dkv",
            "index.html",
            "CNAME",
        ] {
            assert!(!is_a_feeds(path), "{path}");
        }
    }
}
