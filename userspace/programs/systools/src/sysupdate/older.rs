// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Going back by hand to a release that does not bring the settings up to
//! date itself (ADR 1362): 1.0.0-alpha.1 and those before it read the
//! files that are there, and some that a newer release ships name rights
//! they do not know. So `sysupdate rollback` gives them their own back
//! before it. A newer release needs nothing: it does so as it starts.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use manifest::update::{self, Files, Older};
use slots::{Slot, restore};

use super::place::Root;
use crate::util::{Fail, fail};

/// The files beneath a root, `/` but in a test.
struct Tree(PathBuf);

impl Tree {
    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path.trim_start_matches('/'))
    }

    /// Writes `bytes` to a new file at `at`, with the owner and mode of the
    /// one at `like` if that is there, and waits for the disk if `sync`.
    fn write_new(at: &Path, bytes: &[u8], like: &Path, sync: bool) -> io::Result<()> {
        let mut file =
            OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).open(at)?;
        if let Ok(like) = fs::metadata(like) {
            std::os::unix::fs::fchown(&file, Some(like.uid()), Some(like.gid()))?;
            file.set_permissions(fs::Permissions::from_mode(like.mode() & 0o7777))?;
        }
        file.write_all(bytes)?;
        if sync { file.sync_all() } else { Ok(()) }
    }
}

/// `result`, with what failed in words.
fn said<T>(result: io::Result<T>, path: &Path) -> Result<T, String> {
    result.map_err(|err| format!("{}: {}", path.display(), crate::util::strip_os_error(&err)))
}

impl Files for Tree {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let at = self.at(path);
        if fs::symlink_metadata(&at).is_ok_and(|found| found.is_symlink()) {
            return Ok(None);
        }
        match fs::read(&at) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            read => said(read.map(Some), &at),
        }
    }

    fn names(&self, path: &str) -> Result<Vec<(String, bool)>, String> {
        let at = self.at(path);
        let entries = match fs::read_dir(&at) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => said(entries, &at)?,
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = said(entry, &at)?;
            let kind = said(entry.file_type(), &at)?;
            if kind.is_file() || kind.is_dir() {
                names.push((entry.file_name().to_string_lossy().into_owned(), kind.is_dir()));
            }
        }
        Ok(names)
    }

    fn write(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String> {
        let (at, like) = (self.at(path), self.at(like));
        let mut new = at.clone().into_os_string();
        new.push(".new");
        let new = PathBuf::from(new);
        let written = at
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| Tree::write_new(&new, bytes, &like, true))
            .and_then(|()| fs::rename(&new, &at));
        if written.is_err() {
            let _ = fs::remove_file(&new);
        }
        said(written, &at)
    }

    fn write_soon(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String> {
        let (at, like) = (self.at(path), self.at(like));
        let written = at
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| Tree::write_new(&at, bytes, &like, false));
        said(written, &at)
    }

    fn remove(&mut self, path: &str) -> Result<(), String> {
        let at = self.at(path);
        match fs::remove_file(&at) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => said(removed, &at),
        }
    }

    fn sync(&mut self) -> Result<(), String> {
        let at = self.at(update::SETTINGS);
        said(fs::File::open(&at).and_then(|folder| folder.sync_all()), &at)
    }
}

/// Gives the release in the slot `to` its own default settings back, with
/// what the administrator changed in them, if it does not do so itself.
/// `before` says that the settings from before the update from it are kept.
///
/// # Errors
///
/// Which setting could not be given back, and why. The slots are as they
/// were then, and the release that runs brings the settings up to date
/// again at its next start.
pub(super) fn take_back(root: &Root, to: Slot, before: bool) -> Result<(), Fail> {
    let resources = root.slot(to).join("resources");
    let name = |path: &str| Path::new(path).file_name().map_or_else(PathBuf::new, PathBuf::from);
    if resources.join(name(update::DEFAULTS_SUM)).exists() {
        return Ok(());
    }
    let defaults = resources.join(name(update::DEFAULTS));
    let snapshot = root.path(restore::UPDATE).join(restore::BEFORE_SETTINGS);
    let (defaults, snapshot) = (defaults.to_string_lossy(), snapshot.to_string_lossy());
    let older = Older { defaults: &defaults, before: before.then_some(&*snapshot) };
    let failed = update::take_back(&mut Tree("/".into()), older).map_err(fail)?;
    if let Some(first) = failed.first() {
        return Err(fail(format!(
            "cannot give the previous version its own settings back, so this one goes on starting, \
             and mends the settings at its next start: {first}"
        )));
    }
    println!(
        "sysupdate: the default settings are the previous version's again, with what was changed \
         in them: restart soon, as a service that starts again before then goes by them"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_whole_with_the_access_of_the_one_they_are_like() {
        let folder = std::env::temp_dir().join(format!("older-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let mut tree = Tree(folder.clone());
        assert_eq!(tree.read("a/b"), Ok(None));
        assert_eq!(tree.names("a"), Ok(Vec::new()));
        tree.write("a/b", b"one", "a/b").unwrap();
        fs::set_permissions(folder.join("a/b"), fs::Permissions::from_mode(0o640)).unwrap();
        tree.write("a/b", b"two", "a/b").unwrap();
        tree.write_soon("a/c/d", b"three", "a/b").unwrap();
        assert_eq!(tree.read("a/b"), Ok(Some(b"two".to_vec())));
        for path in ["a/b", "a/c/d"] {
            let mode = fs::metadata(folder.join(path)).unwrap().mode();
            assert_eq!(mode & 0o777, 0o640, "{path}");
        }
        let mut names = tree.names("a/").unwrap();
        names.sort();
        assert_eq!(names, [("b".into(), false), ("c".into(), true)]);
        std::os::unix::fs::symlink("b", folder.join("a/link")).unwrap();
        assert_eq!(tree.read("a/link"), Ok(None));
        tree.remove("a/b").unwrap();
        tree.remove("a/b").unwrap();
        assert_eq!(tree.read("a/b"), Ok(None));
        fs::remove_dir_all(&folder).unwrap();
    }
}
