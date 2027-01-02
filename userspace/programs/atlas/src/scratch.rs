// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What tests share: a folder that goes with the test, which can be a
//! person's home.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use dukui::Text;
use dukui::i18n::{Catalog, Translations};
use file_kit::household;
use file_kit::network::Network;
use file_kit::places::Places;

use crate::common::Common;

/// Counts the folders of this process, so that no two tests share one.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A folder that is there while this is.
pub(crate) struct Scratch {
    folder: PathBuf,
    /// What goes with it: itself, or the folder that it is in.
    whole: PathBuf,
}

impl Scratch {
    pub(crate) fn new() -> Scratch {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-{}-{number}", std::process::id());
        // The folder's own path, since the one of the temporary files may
        // be a link.
        let folder = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&folder).unwrap();
        Scratch { whole: folder.clone(), folder }
    }

    /// One called alex, for a picture that shows its name.
    pub(crate) fn of_alex() -> Scratch {
        let mut scratch = Scratch::new();
        scratch.folder.push("alex");
        fs::create_dir(&scratch.folder).unwrap();
        scratch
    }

    /// Its path, with `rest` behind it.
    pub(crate) fn path(&self, rest: &str) -> String {
        let path = if rest.is_empty() { self.folder.clone() } else { self.folder.join(rest) };
        path.into_os_string().into_string().unwrap()
    }

    /// Writes `text` to the file `name`, and makes the folders above it.
    pub(crate) fn write(&self, name: &str, text: &str) {
        let path = self.folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Writes the program `script` to the file `name`. A shell writes it: what
    /// this process has open for writing is open for a moment in whatever
    /// another test starts just then, and does not run (ETXTBSY).
    pub(crate) fn program(&self, name: &str, script: &str) {
        let write = r#"printf '%s' "$1" > "$0" && chmod 755 "$0""#;
        let wrote = Command::new("/bin/sh").args(["-c", write, &self.path(name), script]).status();
        assert!(wrote.unwrap().success(), "writing {name}");
    }

    /// Has the file `name` be changed last on a day long ago, which reads the
    /// same whenever a test runs.
    pub(crate) fn long_ago(&self, name: &str) {
        let day = SystemTime::UNIX_EPOCH + Duration::from_hours(437_676);
        fs::File::options().write(true).open(self.path(name)).unwrap().set_modified(day).unwrap();
    }

    /// Makes the folder `name`, and those above it.
    pub(crate) fn folder(&self, name: &str) {
        fs::create_dir_all(self.folder.join(name)).unwrap();
    }

    /// What the windows of somebody share whose home this is, and who has
    /// this computer for themselves, whoever else has the one of the test.
    pub(crate) fn common(&self) -> Common {
        let common = Common::new(Places::new(self.path("")), NOBODY);
        // The computer's own bundled would ask the person who runs the tests.
        let common = common.with_bundled(&self.folder.join(".others/bundled"));
        common.with_network(self.network()).with_household(self.household())
    }

    /// The other computers that this person knows, whose remote-files a test
    /// plays in the folder `.others`.
    pub(crate) fn network(&self) -> Network {
        Network::in_folder(&self.folder.join(".others"))
    }

    /// The files that say who else is here and what is shared, which are in
    /// the same folder.
    pub(crate) fn household(&self) -> household::Files {
        let at = |name: &str| self.folder.join(".others").join(name);
        household::Files {
            passwd: at("passwd"),
            group: at("group"),
            shared: at("shared.json"),
            served: at("shares.toml"),
        }
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.folder
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.whole);
    }
}

/// A person that no computer has, so that no docd answers a test.
const NOBODY: u32 = 4_000_000_000;

/// What `text` says in English, without the marks around its parts.
pub(crate) fn said(text: &Text) -> String {
    let translations = Translations::new(&["en-US"], &Catalog::new());
    translations.format(text).replace(['\u{2068}', '\u{2069}'], "")
}
