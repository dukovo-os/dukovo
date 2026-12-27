// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's records, kept as JSON in a file of its own folder.
//!
//! Each game defines one serde type for its records and implements
//! [`Records`] for it. A [`Store`] loads and saves that type. Every save
//! reads the file again and merges what it finds into the records first,
//! so two copies of a game running at once lose nothing, and it replaces
//! the file by renaming a finished temporary file over it, so a save is
//! all or nothing. A file that cannot be read as the records is renamed to
//! `<name>.bad` beside it and the game starts from the defaults; look
//! there when a person says their scores vanished.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What a game keeps between runs.
pub trait Records: Serialize + DeserializeOwned + Default {
    /// Keeps the better of each record in `self` and `other`.
    fn merge(&mut self, other: Self);
}

/// What [`Store::load`] found.
#[derive(Debug)]
pub struct Loaded<R> {
    /// The records in the file, or the defaults when there is no file or
    /// it was set aside.
    pub records: R,
    /// Where the file went when it could not be read as the records, so
    /// the game can say so once.
    pub set_aside: Option<PathBuf>,
}

/// One records file in one folder.
#[derive(Clone, Debug)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    /// The file `file_name` in `$HOME`, the sandbox's own folder, which
    /// the game finds at `~/app-data/<the game's name>` wherever the system
    /// keeps it.
    ///
    /// # Errors
    ///
    /// `NotFound` when `HOME` is not set.
    pub fn at_home(file_name: &str) -> io::Result<Store> {
        let home = std::env::var_os("HOME").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "HOME is not set, so there is no folder to keep records in",
            )
        })?;
        Ok(Store::at(Path::new(&home), file_name))
    }

    /// The file `file_name` in `folder`.
    #[must_use]
    pub fn at(folder: &Path, file_name: &str) -> Store {
        Store { path: folder.join(file_name) }
    }

    /// The records in the file, or the defaults when there is no file.
    ///
    /// # Errors
    ///
    /// Any failure to read or rename the file other than its absence.
    pub fn load<R: Records>(&self) -> io::Result<Loaded<R>> {
        let (records, set_aside) = self.read_or_set_aside()?;
        Ok(Loaded { records: records.unwrap_or_default(), set_aside })
    }

    /// Merges what the file holds now into `records` and writes the result
    /// back. The file is replaced whole or not at all, and a failed save
    /// leaves no temporary file. Returns where an unreadable file was set
    /// aside, as [`Store::load`] does.
    ///
    /// # Errors
    ///
    /// Any failure to read, write or rename, with the records not saved.
    pub fn save<R: Records>(&self, records: &mut R) -> io::Result<Option<PathBuf>> {
        let (on_disk, set_aside) = self.read_or_set_aside::<R>()?;
        if let Some(on_disk) = on_disk {
            records.merge(on_disk);
        }
        let mut json = serde_json::to_vec_pretty(records).map_err(io::Error::from)?;
        json.push(b'\n');
        replace_file(&self.path, &json)?;
        Ok(set_aside)
    }

    /// The records in the file, `None` when it is absent or was moved to
    /// the `.bad` name for being unreadable.
    fn read_or_set_aside<R: Records>(&self) -> io::Result<(Option<R>, Option<PathBuf>)> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((None, None)),
            Err(error) => return Err(error),
        };
        if let Ok(records) = serde_json::from_slice(&bytes) {
            return Ok((Some(records), None));
        }
        let mut bad_name: OsString = self.path.as_os_str().to_owned();
        bad_name.push(".bad");
        let bad = PathBuf::from(bad_name);
        // A rename replaces an older .bad file, so only the latest
        // unreadable file is kept.
        fs::rename(&self.path, &bad)?;
        Ok((None, Some(bad)))
    }
}

/// Writes `contents` to a temporary file beside `path`, syncs it and
/// renames it over `path`. The temporary name holds the process number so
/// two copies of a game saving at once do not share one.
fn replace_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut temporary_name: OsString = path.as_os_str().to_owned();
    temporary_name.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary_name);
    let written = write_synced(&temporary, contents).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // The save already failed, and a leftover temporary file is
        // harmless beside it, so its removal failing is not reported.
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_synced(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
    struct Scores {
        best: BTreeMap<String, u32>,
        furthest_level: u32,
    }

    impl Records for Scores {
        fn merge(&mut self, other: Scores) {
            for (name, score) in other.best {
                let kept = self.best.entry(name).or_insert(0);
                *kept = (*kept).max(score);
            }
            self.furthest_level = self.furthest_level.max(other.furthest_level);
        }
    }

    fn scores(best: &[(&str, u32)], furthest_level: u32) -> Scores {
        let best = best.iter().map(|&(name, score)| (name.to_owned(), score)).collect();
        Scores { best, furthest_level }
    }

    /// A folder under the system's temporary folder that goes when the
    /// test ends.
    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new() -> TempFolder {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "game-kit-scores-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            TempFolder(path)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            // A folder that is already gone leaves nothing to clean.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn no_file_gives_the_defaults() {
        let folder = TempFolder::new();
        let loaded = Store::at(&folder.0, "scores.json").load::<Scores>().unwrap();
        assert_eq!(loaded.records, Scores::default());
        assert!(loaded.set_aside.is_none());
    }

    #[test]
    fn a_save_then_a_load_gives_the_records_back() {
        let folder = TempFolder::new();
        let store = Store::at(&folder.0, "scores.json");
        let mut records = scores(&[("normal", 120), ("fast", 40)], 3);
        assert!(store.save(&mut records).unwrap().is_none());
        let loaded = store.load::<Scores>().unwrap();
        assert_eq!(loaded.records, records);
        assert_eq!(names_in(&folder.0), ["scores.json"]);
    }

    #[test]
    fn the_file_is_pretty_json_ending_in_a_newline() {
        let folder = TempFolder::new();
        let store = Store::at(&folder.0, "scores.json");
        store.save(&mut scores(&[("normal", 5)], 1)).unwrap();
        let text = fs::read_to_string(folder.0.join("scores.json")).unwrap();
        assert!(text.contains("\n  \"best\""));
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn two_stores_of_one_file_keep_the_higher_of_each_record() {
        let folder = TempFolder::new();
        let first = Store::at(&folder.0, "scores.json");
        let second = Store::at(&folder.0, "scores.json");
        let mut first_records = scores(&[("normal", 100), ("fast", 10)], 2);
        let mut second_records = scores(&[("normal", 60), ("fast", 90)], 5);

        first.save(&mut first_records).unwrap();
        second.save(&mut second_records).unwrap();
        first.save(&mut first_records).unwrap();

        let expected = scores(&[("normal", 100), ("fast", 90)], 5);
        assert_eq!(second_records, expected);
        assert_eq!(first_records, expected);
        assert_eq!(first.load::<Scores>().unwrap().records, expected);
    }

    #[test]
    fn a_bad_file_is_set_aside_and_named() {
        let folder = TempFolder::new();
        let path = folder.0.join("scores.json");
        let store = Store::at(&folder.0, "scores.json");
        fs::write(&path, "{ not json").unwrap();

        let loaded = store.load::<Scores>().unwrap();
        let bad = folder.0.join("scores.json.bad");
        assert_eq!(loaded.records, Scores::default());
        assert_eq!(loaded.set_aside.as_deref(), Some(bad.as_path()));
        assert_eq!(fs::read_to_string(&bad).unwrap(), "{ not json");
        assert!(!path.exists());
    }

    #[test]
    fn json_of_the_wrong_type_is_set_aside_too() {
        let folder = TempFolder::new();
        let store = Store::at(&folder.0, "scores.json");
        fs::write(folder.0.join("scores.json"), "[1, 2, 3]").unwrap();
        assert!(store.load::<Scores>().unwrap().set_aside.is_some());
    }

    #[test]
    fn a_newer_bad_file_replaces_an_older_one() {
        let folder = TempFolder::new();
        let store = Store::at(&folder.0, "scores.json");
        fs::write(folder.0.join("scores.json.bad"), "older").unwrap();
        fs::write(folder.0.join("scores.json"), "newer").unwrap();
        store.load::<Scores>().unwrap();
        let bad = fs::read_to_string(folder.0.join("scores.json.bad")).unwrap();
        assert_eq!(bad, "newer");
    }

    #[test]
    fn a_save_over_a_bad_file_sets_it_aside_and_names_it() {
        let folder = TempFolder::new();
        let store = Store::at(&folder.0, "scores.json");
        fs::write(folder.0.join("scores.json"), "garbage").unwrap();
        let mut records = scores(&[("normal", 7)], 1);
        let set_aside = store.save(&mut records).unwrap();
        assert_eq!(set_aside, Some(folder.0.join("scores.json.bad")));
        assert_eq!(store.load::<Scores>().unwrap().records, records);
    }

    #[test]
    fn a_save_into_a_folder_that_cannot_be_written_fails() {
        let folder = TempFolder::new();
        let missing = folder.0.join("no-such-folder");
        let store = Store::at(&missing, "scores.json");
        assert!(store.save(&mut scores(&[("normal", 1)], 1)).is_err());
        assert!(!missing.exists());
        assert!(names_in(&folder.0).is_empty());
    }

    #[test]
    fn a_failed_rename_leaves_no_temporary_file() {
        let folder = TempFolder::new();
        let target = folder.0.join("scores.json");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("occupant"), "x").unwrap();
        assert!(replace_file(&target, b"{}").is_err());
        assert_eq!(names_in(&folder.0), ["scores.json"]);
    }
}
