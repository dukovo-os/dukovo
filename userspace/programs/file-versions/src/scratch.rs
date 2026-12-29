// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A place with snapshots, for the tests: folders, which stand for both.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::{Earlier, Snapshot};

/// A folder with the place in `now` and its snapshots beside it, which goes
/// when the test ends.
pub struct Scratch {
    pub path: PathBuf,
    snapshots: Vec<Snapshot>,
}

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let name = format!("file-versions-{}-{name}", std::process::id());
        let path = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir_all(path.join("now")).unwrap();
        Scratch { path, snapshots: Vec::new() }
    }

    /// `inner` of the place as it is now.
    pub fn now(&self, inner: &str) -> PathBuf {
        self.path.join("now").join(inner)
    }

    /// Writes `text` into the file `inner` of the place, as changed at
    /// `modified`, in seconds since 1970.
    pub fn write(&self, inner: &str, text: &str, modified: u64) {
        let path = self.now(inner);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(modified)).unwrap();
    }

    /// Makes a snapshot of the place, as at `made`. Its files are other
    /// ones to the system, which keep their times.
    pub fn snapshot(&mut self, made: i64) -> &Snapshot {
        let folder = self.path.join(format!("snapshot-{made}"));
        copy(&self.path.join("now"), &folder);
        self.snapshots.push(Snapshot { name: made.to_string(), made, folder });
        self.snapshots.last().unwrap()
    }

    /// The earlier versions of `inner`.
    pub fn earlier(&self, inner: &str) -> Earlier {
        Earlier::new(self.path.join("now"), inner.into(), self.snapshots.clone())
    }
}

/// Copies the folder `from` to `to`, with the rights of its folders and the
/// times of its files.
fn copy(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else if entry.file_type().unwrap().is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(entry.path()).unwrap(), to).unwrap();
        } else {
            fs::copy(entry.path(), &to).unwrap();
            let modified = entry.metadata().unwrap().modified().unwrap();
            fs::File::options().write(true).open(&to).unwrap().set_modified(modified).unwrap();
        }
    }
    // Once all is in it, as one may be closed to writing.
    fs::set_permissions(to, fs::metadata(from).unwrap().permissions()).unwrap();
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
