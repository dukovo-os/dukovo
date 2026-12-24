// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What tests share: a folder that goes with the test, which can be a
//! person's home.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use dukui::Text;
use dukui::i18n::{Catalog, Translations};
use file_kit::places::Places;

use crate::common::Common;

/// Counts the folders of this process, so that no two tests share one.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A folder that is there while this is.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Scratch {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-{}-{number}", std::process::id());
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

    /// Writes `text` to the file `name`, and makes the folders above it.
    pub(crate) fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Has the file `name` be changed last on a day long ago, which reads the
    /// same whenever a test runs.
    pub(crate) fn long_ago(&self, name: &str) {
        let day = SystemTime::UNIX_EPOCH + Duration::from_hours(437_676);
        fs::File::options().write(true).open(self.path(name)).unwrap().set_modified(day).unwrap();
    }

    /// Makes the folder `name`, and those above it.
    pub(crate) fn folder(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap();
    }

    /// What the windows of somebody share whose home this is.
    pub(crate) fn common(&self) -> Common {
        Common::new(Places::new(self.path("")), NOBODY)
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A person that no computer has, so that no docd answers a test.
const NOBODY: u32 = 4_000_000_000;

/// What `text` says in English, without the marks around its parts.
pub(crate) fn said(text: &Text) -> String {
    let translations = Translations::new(&["en-US"], &Catalog::new());
    translations.format(text).replace(['\u{2068}', '\u{2069}'], "")
}
