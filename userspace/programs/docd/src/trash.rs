// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in the Trash, and what has been there for too long.
//!
//! A file goes for good once it was in the Trash for as many days as the
//! person says (`trash.days` in files.json(5)). A clock that is wrong, as
//! when a computer's battery is empty, must not delete a file early. So the
//! day counts on which docd first saw the file there, by a clock that
//! timed(8) had set, and only such a clock says that its time is over.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use file_job::bins;
use file_job::files::Files;
use file_work::ask::{ITEMS_MAX, Trashed};
use file_work::lines::ROWS_BYTES;
use file_work::plan::{Item, Person};
use file_work::said::Group;
use file_work::split;
use serde::{Deserialize, Serialize};

/// The seconds of a day.
const DAY: i64 = 24 * 60 * 60;

/// How long a drive that is gone may stay away before nothing is known any
/// more of what is in its Trash.
const AWAY_MAX: i64 = 366;

/// What docd knows of what is in the Trash.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// Each file by its path there.
    files: BTreeMap<String, First>,
}

/// When a file was first seen in the Trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct First {
    /// The day, counted from 1970.
    day: i64,
    /// When it was put there, as the Trash says: another file with its name
    /// has another time.
    when: Option<String>,
}

impl Known {
    /// What the file at `path` says; nothing when it says nothing.
    #[must_use]
    pub fn read(path: &Path) -> Known {
        let text = fs::read(path).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    /// Writes it to the file at `path`.
    ///
    /// # Errors
    ///
    /// What writing it fails with. Then the file is as it was.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let new = path.with_extension("new");
        let mut file = OpenOptions::new();
        let mut file = file.write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        file.write_all(&serde_json::to_vec(self).map_err(io::Error::from)?)?;
        file.sync_all()?;
        fs::rename(&new, path)
    }

    /// Takes what is in the Trash today, and gives what has been there for
    /// `days`, up to as many as one job takes.
    pub fn look<F: Files>(
        &mut self,
        files: &F,
        person: &Person,
        today: i64,
        days: Option<u32>,
    ) -> Vec<Item> {
        let bins = bins::all(files, person);
        let mut known = std::mem::take(&mut self.files);
        let mut old = Vec::new();
        bins::trashed(files, &bins, |trashed, seen| {
            let first = known.remove(&trashed.at).filter(|first| first.when == trashed.when);
            // A day that is still to come was said by a clock that was
            // wrong then.
            let day = first.map_or(today, |first| first.day.min(today));
            if days.is_some_and(|days| today - day >= i64::from(days)) && old.len() < ITEMS_MAX {
                old.push(Item { seen: Some(seen), ..Item::new(trashed.at.clone()) });
            }
            self.files.insert(trashed.at, First { day, when: trashed.when });
        });
        // Of what is no more in a Trash that is there, nothing stays known.
        let is_away = |path: &str, first: &First| {
            let bin = split(path).map(|(bin, _)| bin);
            bins.iter().all(|here| Some(&*here.path) != bin) && today - first.day < AWAY_MAX
        };
        self.files.extend(known.into_iter().filter(|(path, first)| is_away(path, first)));
        old
    }

    /// When `trashed` goes for good, in seconds from 1970, if it goes after
    /// `days` and it is known since when it is there.
    #[must_use]
    pub fn until(&self, trashed: &Trashed, days: Option<u32>) -> Option<i64> {
        let first = self.files.get(&trashed.at).filter(|first| first.when == trashed.when)?;
        Some((first.day + i64::from(days?)) * DAY)
    }
}

/// The day of a moment in seconds from 1970.
#[must_use]
pub fn day(seconds: i64) -> i64 {
    seconds.div_euclid(DAY)
}

/// Whether timed(8) set the clock since the computer started, by what it
/// says of itself.
#[must_use]
pub fn is_clock_set(status: &str) -> bool {
    status.starts_with("Synchronized: yes")
}

/// Where the Trash is listed from.
#[derive(Clone, Debug)]
pub struct Trash {
    /// Whose it is.
    pub person: Person,
    /// The file with what is [`Known`].
    pub known: PathBuf,
    /// The system's settings of files, and the person's own.
    pub settings: (PathBuf, PathBuf),
    /// What timed(8) says of itself.
    pub clock: PathBuf,
}

impl Trash {
    fn days(&self) -> Option<u32> {
        // The programs that show the settings say what is wrong in them.
        let (system, own) = &self.settings;
        settings_file::files::Files::read(system, Some(own)).0.trash.days
    }

    /// Gives all that is there to `each`, in groups.
    pub fn list<F: Files>(&self, files: &F, mut each: impl FnMut(Group<Trashed>)) {
        let (known, days) = (Known::read(&self.known), self.days());
        let (mut rows, mut bytes) = (Vec::new(), 0);
        let bins = bins::all(files, &self.person);
        bins::trashed(files, &bins, |mut trashed, _| {
            trashed.until = known.until(&trashed, days);
            let size = 300 + 2 * trashed.at.len() + trashed.from.as_ref().map_or(0, String::len);
            if bytes + size > ROWS_BYTES {
                bytes = 0;
                each(Group { rows: std::mem::take(&mut rows), more: true });
            }
            bytes += size;
            rows.push(trashed);
        });
        each(Group { rows, more: false });
    }

    /// Gives what has been there for too long at the moment `now`, in
    /// seconds from 1970.
    ///
    /// # Errors
    ///
    /// When what is known cannot be written.
    pub fn old<F: Files>(&self, files: &F, now: i64) -> io::Result<Vec<Item>> {
        if !is_clock_set(&fs::read_to_string(&self.clock).unwrap_or_default()) {
            return Ok(Vec::new());
        }
        let mut known = Known::read(&self.known);
        let old = known.look(files, &self.person, day(now), self.days());
        known.write(&self.known)?;
        Ok(old)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;

    use file_job::system::System;
    use file_work::plan::Person;

    use super::{First, Known, Trash, is_clock_set};

    /// A home with a Trash that goes with the test.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let home = std::env::temp_dir().join(format!("docd-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&home);
            for folder in ["files", "info"] {
                fs::create_dir_all(home.join(".local/share/Trash").join(folder)).unwrap();
            }
            Home(home.canonicalize().unwrap())
        }

        fn throw(&self, name: &str, when: &str) -> String {
            let trash = self.0.join(".local/share/Trash");
            let info = format!("[Trash Info]\nPath=/{name}\nDeletionDate={when}\n");
            fs::write(trash.join(format!("info/{name}.trashinfo")), info).unwrap();
            fs::write(trash.join("files").join(name), name).unwrap();
            trash.join("files").join(name).into_os_string().into_string().unwrap()
        }

        fn person(&self) -> Person {
            Person { uid: sysapi::process::uid(), home: self.0.to_str().unwrap().into() }
        }

        /// The names of what is old on the day `today`.
        fn old(&self, known: &mut Known, today: i64) -> Vec<String> {
            let old = known.look(&System, &self.person(), today, Some(30));
            old.into_iter().map(|item| item.path.rsplit('/').next().unwrap().into()).collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_is_old_by_the_days_it_was_seen_there() {
        let home = Home::new("old");
        let mut known = Known::default();
        // What the Trash says of the time counts for nothing: the clock was
        // wrong then.
        home.throw("a", "1970-01-01T00:00:00");
        assert_eq!(home.old(&mut known, 20_000), [""; 0]);
        home.throw("b", "2026-12-23T10:00:00");
        assert_eq!(home.old(&mut known, 20_029), [""; 0]);
        assert_eq!(home.old(&mut known, 20_030), ["a"]);
        // Another file with the name of one that was taken out is new.
        home.throw("a", "2026-12-24T10:00:00");
        assert_eq!(home.old(&mut known, 20_058), [""; 0]);
        assert_eq!(home.old(&mut known, 20_059), ["b"]);
        // One that came on a day that is still to come is new today.
        home.throw("c", "2026-12-24T10:00:00");
        home.old(&mut known, 90_000);
        assert_eq!(home.old(&mut known, 20_060), ["b"]);
        assert_eq!(known.look(&System, &home.person(), 99_999, None), []);
    }

    #[test]
    fn what_is_on_a_drive_that_is_away_stays_known_for_a_year() {
        let home = Home::new("away");
        let first = First { day: 100, when: None };
        let gone = home.0.join(".local/share/Trash/files/gone").to_str().unwrap().to_owned();
        let away = "/volumes/STICK/.Trash-1000/files/a".to_owned();
        let files = BTreeMap::from([(gone, first.clone()), (away.clone(), first)]);
        let mut known = Known { files };
        home.old(&mut known, 200);
        assert_eq!(known.files.keys().collect::<Vec<_>>(), [&away]);
        home.old(&mut known, 466);
        assert_eq!(known, Known::default());
    }

    #[test]
    fn the_trash_says_when_a_file_goes_and_keeps_all_while_the_clock_is_not_set() {
        let home = Home::new("list");
        let path = home.throw("a", "2026-12-23T10:00:00");
        let trash = Trash {
            person: home.person(),
            known: home.0.join("trash.json"),
            settings: (home.0.join("system.json"), home.0.join("own.json")),
            clock: home.0.join("clock"),
        };
        fs::write(&trash.settings.0, "{\"trash\": {\"days\": 2}}").unwrap();
        let until = || {
            let mut rows = Vec::new();
            trash.list(&System, |group| rows.extend(group.rows));
            assert_eq!((rows.len(), &rows[0].at), (1, &path));
            rows[0].until
        };
        let day = 24 * 60 * 60;
        assert_eq!(trash.old(&System, 20 * day).unwrap(), []);
        assert_eq!(until(), None);
        fs::write(&trash.clock, "Synchronized: yes, at 10:00").unwrap();
        assert_eq!(trash.old(&System, 20 * day + 5).unwrap(), []);
        assert_eq!(until(), Some(22 * day));
        assert_eq!(trash.old(&System, 22 * day).unwrap().len(), 1);
        fs::write(&trash.settings.0, "{\"trash\": {\"days\": \"never\"}}").unwrap();
        assert_eq!((trash.old(&System, 99 * day).unwrap(), until()), (vec![], None));
        assert!(!is_clock_set("Synchronized: no; at 10:00 no server gave the time"));
    }
}
