// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in the Trash, and what has been there for too long.
//!
//! A file goes for good once it was in the Trash for as many days as the
//! person says (`trash.days` in files.json(5)). A clock that is wrong, as
//! when a computer's battery is empty, must not delete a file early. So the
//! day counts on which docd first saw the file there, by a clock that
//! timed(8) keeps, and only such a clock says that its time is over. One that
//! anybody else set since counts for nothing.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use file_job::bins;
use file_job::files::Files;
use file_work::ask::{ITEMS_MAX, Trashed};
use file_work::lines::ROWS_BYTES;
use file_work::plan::{Item, Person};
use file_work::said::Group;
use file_work::split;
use serde::{Deserialize, Serialize};

use crate::kept;

/// The seconds of a day.
const DAY: i64 = 24 * 60 * 60;

/// How long what timed(8) says of the clock holds, in seconds. While it runs
/// it says it anew every 17 minutes at the latest, so what was said
/// at another time was said before somebody else set the clock.
const CLOCK_HOLDS: i64 = 60 * 60;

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
        kept::write(path, self)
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

    /// Takes what is `new` there, but for what is known by now.
    fn add(&mut self, new: BTreeMap<String, First>) {
        for (path, first) in new {
            if self.files.get(&path).is_none_or(|known| known.when != first.when) {
                self.files.insert(path, first);
            }
        }
    }
}

impl First {
    /// When a file that goes after `days` goes for good, in seconds from
    /// 1970.
    fn until(&self, days: Option<u32>) -> Option<i64> {
        Some((self.day + i64::from(days?)) * DAY)
    }
}

/// The day of a moment in seconds from 1970.
#[must_use]
pub fn day(seconds: i64) -> i64 {
    seconds.div_euclid(DAY)
}

/// Whether timed(8) keeps the clock, by what it says of itself.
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
    /// Held by the one who changes what is known.
    pub turn: Arc<Mutex<()>>,
}

impl Trash {
    /// After how many days files go; none while they stay. They do while
    /// anything in the settings is wrong, since what the person chose may be
    /// what does not read. The programs that show the settings say what it
    /// is.
    fn days(&self) -> Option<u32> {
        let (system, own) = &self.settings;
        let (files, wrong) = settings_file::files::Files::read(system, Some(own));
        files.trash.days.filter(|_| wrong.is_empty())
    }

    /// The day of the moment `now`, in seconds from 1970, unless the clock
    /// may be wrong.
    fn today(&self, now: i64) -> Option<i64> {
        let status = fs::read_to_string(&self.clock).ok()?;
        let said = fs::metadata(&self.clock).ok()?.modified().ok()?;
        let said = said.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
        let holds = (now - i64::try_from(said).ok()?).abs() < CLOCK_HOLDS;
        (is_clock_set(&status) && holds).then(|| day(now))
    }

    /// Gives all that is there at the moment `now`, in seconds from 1970, to
    /// `each`, in groups. The days of what is new there count from now on.
    ///
    /// # Errors
    ///
    /// When what is new cannot be written down. All of it was given then.
    pub fn list<F: Files>(
        &self,
        files: &F,
        now: i64,
        mut each: impl FnMut(Group<Trashed>),
    ) -> io::Result<()> {
        let (known, days, today) = (Known::read(&self.known), self.days(), self.today(now));
        let mut new = BTreeMap::new();
        let (mut rows, mut bytes) = (Vec::new(), 0);
        let bins = bins::all(files, &self.person);
        bins::trashed(files, &bins, |mut trashed, _| {
            let first = known.files.get(&trashed.at).filter(|first| first.when == trashed.when);
            trashed.until = match (first, today) {
                (Some(first), _) => first.until(days),
                (None, Some(day)) => {
                    let first = First { day, when: trashed.when.clone() };
                    let until = first.until(days);
                    new.insert(trashed.at.clone(), first);
                    until
                }
                (None, None) => None,
            };
            let size = 300 + 2 * trashed.at.len() + trashed.from.as_ref().map_or(0, String::len);
            if bytes + size > ROWS_BYTES {
                bytes = 0;
                each(Group { rows: std::mem::take(&mut rows), more: true });
            }
            bytes += size;
            rows.push(trashed);
        });
        each(Group { rows, more: false });
        if new.is_empty() {
            return Ok(());
        }
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = Known::read(&self.known);
        known.add(new);
        known.write(&self.known)
    }

    /// Gives what has been there for too long at the moment `now`, in
    /// seconds from 1970.
    ///
    /// # Errors
    ///
    /// When what is known cannot be written.
    pub fn old<F: Files>(&self, files: &F, now: i64) -> io::Result<Vec<Item>> {
        let Some(today) = self.today(now) else { return Ok(Vec::new()) };
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = Known::read(&self.known);
        let old = known.look(files, &self.person, today, self.days());
        known.write(&self.known)?;
        Ok(old)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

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
            turn: Arc::default(),
        };
        fs::write(&trash.settings.0, "{\"trash\": {\"days\": 2}}").unwrap();
        let until = |now| {
            let mut rows = Vec::new();
            trash.list(&System, now, |group| rows.extend(group.rows)).unwrap();
            assert_eq!((rows.len(), &rows[0].at), (1, &path));
            rows[0].until
        };
        let day = 24 * 60 * 60;
        // timed(8) says how the clock is every few minutes.
        let says = |text: &str, at: i64| {
            fs::write(&trash.clock, text).unwrap();
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(at.unsigned_abs());
            File::options().write(true).open(&trash.clock).unwrap().set_modified(at).unwrap();
        };
        let yes = |at| says("Synchronized: yes, at 10:00", at);
        assert_eq!(trash.old(&System, 20 * day).unwrap(), []);
        assert_eq!(until(20 * day), None);
        yes(20 * day);
        // The first who looks says since when it is there.
        assert_eq!(until(20 * day + 5), Some(22 * day));
        yes(21 * day);
        assert_eq!(trash.old(&System, 21 * day).unwrap(), []);
        assert_eq!(until(21 * day), Some(22 * day));
        // A clock that was set since, by hand or by any program, counts for
        // nothing: the file neither goes nor gets another day.
        assert_eq!(trash.old(&System, 99 * day).unwrap(), []);
        assert_eq!(trash.old(&System, 2 * day).unwrap(), []);
        says("Synchronized: no; set by hand at 10:00", 99 * day);
        assert_eq!(trash.old(&System, 99 * day).unwrap(), []);
        yes(22 * day);
        assert_eq!(trash.old(&System, 22 * day).unwrap().len(), 1);
        // Another file with its name has days of its own.
        home.throw("a", "2026-12-25T10:00:00");
        assert_eq!(until(22 * day), Some(24 * day));
        yes(23 * day);
        assert_eq!(trash.old(&System, 23 * day).unwrap(), []);
        fs::write(&trash.settings.0, "{\"trash\": {\"days\": \"never\"}}").unwrap();
        yes(99 * day);
        assert_eq!((trash.old(&System, 99 * day).unwrap(), until(99 * day)), (vec![], None));
        // Nobody knows what a file says that does not read.
        for (file, text) in [(&trash.settings.0, "{\"trash\": {"), (&trash.settings.1, "{,")] {
            fs::write(&trash.settings.0, "{\"trash\": {\"days\": 2}}").unwrap();
            fs::write(file, text).unwrap();
            assert_eq!((trash.old(&System, 99 * day).unwrap(), until(99 * day)), (vec![], None));
        }
        assert!(!is_clock_set("Synchronized: no; at 10:00 no server gave the time"));
    }
}
