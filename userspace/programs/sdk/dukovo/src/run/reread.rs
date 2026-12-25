// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app that runs can show without being started again: an app made
//! with DukUI that is watched reads its words and pictures anew when it is
//! sent SIGUSR1 (`dukui`'s `app::told`), from its folder, which `dukovo`
//! has sent the new files to.

use std::collections::BTreeMap;
use std::path::Path;

use app_build::project::ICON_AT;
use app_build::{Context, Error, Result};
use dkv::sbom::SBOM;
use dkv::sums::{self, LIST};

/// The folder of a bundle with the app's words.
const WORDS: &str = "i18n";
/// The folder with what AI clients read, not the app.
const SKILLS: &str = "skills";
/// The endings of the pictures DukUI reads.
const PICTURES: [&str; 6] = ["svg", "png", "webp", "jpg", "jpeg", "gif"];

/// The files of a bundle's folder, each with its hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files(BTreeMap<String, [u8; 32]>);

impl Files {
    /// What the list says that `folder` was signed with.
    ///
    /// # Errors
    ///
    /// If it cannot be read.
    pub fn of(folder: &Path) -> Result<Files> {
        let list = folder.join(LIST);
        let reading = || format!("reading {}", list.display());
        let text = std::fs::read_to_string(&list).context(reading)?;
        let entries = sums::read(&text).map_err(Error::new)?;
        Ok(Files(entries.into_iter().map(|entry| (entry.path, entry.sha256)).collect()))
    }

    /// Whether an app that was started with these files is the same as one
    /// started with `next` once it has read its words and pictures again.
    #[must_use]
    pub fn need_no_start(&self, next: &Files) -> bool {
        let Files(before) = self;
        let Files(after) = next;
        let mut names = before.keys().chain(after.keys());
        names.all(|name| before.get(name) == after.get(name) || needs_no_start(name))
    }
}

/// Whether an app that runs may have another file `name` in its bundle: one
/// that it reads again, or the list of what it is made of, which has the time
/// of its making and which no app reads. Its own icon is a picture too, which
/// the desktop shows and learns of when the app starts.
fn needs_no_start(name: &str) -> bool {
    if name == SBOM {
        return true;
    }
    let (Some((folder, _)), Some((path, ending))) = (name.split_once('/'), name.rsplit_once('.'))
    else {
        return false;
    };
    let is_picture = PICTURES.iter().any(|known| ending.eq_ignore_ascii_case(known));
    folder == WORDS || (is_picture && folder != SKILLS && path != ICON_AT)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: [(&str, u8); 6] = [
        ("bin/notes", 1),
        ("i18n/de/main.ftl", 2),
        ("manifest.json", 3),
        ("pictures/empty.png", 4),
        ("resources/app.svg", 5),
        ("sbom.spdx", 6),
    ];

    fn files(files: &[(&str, u8)]) -> Files {
        Files(files.iter().map(|(name, hash)| ((*name).to_owned(), [*hash; 32])).collect())
    }

    /// The app's files with one that is another, or more.
    fn with(name: &'static str) -> Files {
        let Files(mut changed) = files(&APP);
        changed.insert(name.to_owned(), [9; 32]);
        Files(changed)
    }

    #[test]
    fn other_words_and_pictures_need_no_start() {
        let app = files(&APP);
        assert!(app.need_no_start(&app));
        for name in ["i18n/de/main.ftl", "i18n/fr/main.ftl", "pictures/empty.png", "art/a/b.SVG"] {
            assert!(app.need_no_start(&with(name)), "{name}");
            assert!(with(name).need_no_start(&app), "{name} as it was, or gone");
        }
    }

    /// It has the time at which the app was made ready.
    #[test]
    fn another_list_of_what_the_app_is_made_of_needs_none() {
        assert!(files(&APP).need_no_start(&with("sbom.spdx")));
    }

    #[test]
    fn any_other_file_needs_one() {
        let app = files(&APP);
        for name in [
            "bin/notes",
            "manifest.json",
            "logo.png",
            "resources/app.svg",
            "commands/main.toml",
            "skills/notes/how.png",
            "data/a.txt",
        ] {
            assert!(!app.need_no_start(&with(name)), "{name}");
            assert!(!with(name).need_no_start(&app), "{name} as it was, or gone");
        }
    }
}
