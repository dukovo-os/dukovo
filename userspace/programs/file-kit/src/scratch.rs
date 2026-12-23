// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder of a test, which goes with it.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// Counts the folders of this process, so that no two tests share one.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A folder that is there while this is.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Scratch {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("file-kit-{}-{number}", std::process::id());
        // The folder's own path, since the one of the temporary files may
        // be a link.
        let folder = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&folder).unwrap();
        Scratch(folder)
    }

    /// Its path, with `rest` behind it.
    pub(crate) fn path(&self, rest: &str) -> String {
        let path = if rest.is_empty() { self.0.clone() } else { self.0.join(rest) };
        path.into_os_string().into_string().unwrap()
    }

    /// Writes `text` to the file `name`.
    pub(crate) fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    /// Makes the folder `name`, and those above it.
    pub(crate) fn folder(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap();
    }

    pub(crate) fn remove(&self, name: &str) {
        let path = self.0.join(name);
        if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.unwrap();
    }

    pub(crate) fn rename(&self, from: &str, to: &str) {
        fs::rename(self.0.join(from), self.0.join(to)).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
