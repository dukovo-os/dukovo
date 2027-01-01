// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app does not change in a folder that it was handed, whatever the
//! person thought of when they chose it: what the desktop runs or goes by
//! ([`launchers::trusted`], ADR 1214), the notes of who changed a setting,
//! which Put back goes by, the folder that bundled(8) takes an app's data
//! from as it first runs (ADR 1099), and docd's own folder, which says what
//! each app has.
//!
//! A person who keeps their settings elsewhere has links on the way to them,
//! so the names that the desktop goes by are followed to where the files are,
//! and each link on the way is kept as well. The app may read all of it that
//! it is shown, and it changes the rest of the folder. Only a file that the
//! person chose itself is the app's to change: a person may edit their
//! settings.
//!
//! What is guarded is so by whatever name it is reached. Capitals do not count,
//! since a drive with FAT finds a file whatever they are; on any other the app
//! changes no name that differs in them alone. On a drive other than that of the
//! home, which has one name for a file, it counts which file it is.
//!
//! This is found when an app starts. A place that the person moves while it
//! runs is found with the next one.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use file_job::files;
use file_job::system::System;
use file_work::{is_in, join, split};
use launchers::own::NAMES_MAX;
use launchers::trusted;
use settings_file::lately::Lately;
use settings_file::{locked_by, written_in};

use crate::way::{Way, way};

/// Something that apps leave alone, with what is in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Kept {
    /// Its real path.
    path: String,
    /// Whether its drive has one name alone for a file.
    is_exact: bool,
}

/// All that apps leave alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guarded(Vec<Kept>);

impl Guarded {
    /// Those of the person with this `home`, whose docd has `state`.
    #[must_use]
    pub fn of(home: &str, state: &str) -> Guarded {
        let mut kept = vec![state.to_owned()];
        let mut follow = |path: &str| {
            let Way { links, end } = way(path, |_| false).unwrap_or_default();
            kept.extend(links);
            kept.push(end.clone());
            end
        };
        for file in trusted::SETTINGS {
            let file = follow(&join(home, file));
            // Whoever had these could change the file as it is written, or
            // keep others from it.
            if let Some((folder, name)) = split(&file) {
                follow(&join(folder, &locked_by(name)));
                follow(&join(folder, &written_in(name)));
            }
        }
        for folder in trusted::FOLDERS {
            let folder = follow(&join(home, folder));
            let files = fs::read_dir(&folder).into_iter().flatten().take(NAMES_MAX).flatten();
            for file in files {
                if file.file_type().is_ok_and(|kind| kind.is_symlink())
                    && let Some(name) = file.file_name().to_str()
                {
                    follow(&join(&folder, name));
                }
            }
        }
        follow(&join(home, trusted::APP_DATA));
        let notes = Lately::file(Path::new(home));
        if let Some(folder) = notes.parent().and_then(Path::to_str) {
            follow(folder);
        }
        kept.sort_unstable();
        kept.dedup();
        let home = way(home, |_| false).unwrap_or_default().end;
        let with_home = |path: String| Kept { is_exact: is_with(&home, &path), path };
        Guarded(kept.into_iter().map(with_home).collect())
    }

    /// Those that what is at `path`, in what was handed over at `chosen`, is or
    /// is in, and those that are in it. One that `chosen` is or is in does not
    /// count. None if a drive does not say.
    fn met(&self, chosen: &str, path: &str) -> Option<[BTreeSet<&str>; 2]> {
        let met = |path| {
            let all = self.0.iter().map(|kept| (kept.path.as_str(), kept.is_exact));
            files::met(&System, path, all).ok()
        };
        let mut found = met(path)?;
        if found.iter().any(|found| !found.is_empty()) {
            let [chosen, _] = met(chosen)?;
            found.iter_mut().for_each(|found| found.retain(|kept| !chosen.contains(kept)));
        }
        Some(found)
    }

    /// Whether what is at `path`, in what was handed over at `chosen`, stays
    /// as it is.
    #[must_use]
    pub fn keeps(&self, chosen: &str, path: &str) -> bool {
        self.met(chosen, path).is_none_or(|[within, _]| !within.is_empty())
    }

    /// Whether what is at `path` keeps its name and its place: it is one of
    /// them, or a folder on the way to one.
    #[must_use]
    pub fn holds(&self, chosen: &str, path: &str) -> bool {
        self.met(chosen, path).is_none_or(|met| met.iter().any(|kept| !kept.is_empty()))
    }
}

/// Whether what is at `path`, there or not, is in the `home` and on its drive,
/// which has one name for each file, as drives do that keep whose a file is.
fn is_with(home: &str, path: &str) -> bool {
    let number = |path: &str| fs::metadata(path).map(|facts| facts.dev()).ok();
    let mut at = path;
    while let Some((folder, _)) = split(at) {
        if let Some(drive) = number(folder) {
            return is_in(folder, home) && Some(drive) == number(home);
        }
        at = folder;
    }
    false
}
