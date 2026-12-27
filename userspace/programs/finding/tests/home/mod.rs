// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of `home.txt` in a scratch folder, and the questions of
//! `questions.txt`. findd's tests ask its index the same.

use std::fmt::Write;
use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use sysapi::time::{Civil, from_local};

/// The files, which are gone with this.
pub struct Home(PathBuf);

/// A question, and what it finds.
pub struct Asked {
    pub typed: String,
    pub folder: String,
    pub inside: bool,
    found: Vec<String>,
    /// Whether more is found.
    more: bool,
}

/// The second from 1970 of a day of the local calendar, at this hour.
fn moment(day: &str, hour: u32) -> i64 {
    let part: Vec<u32> = day.split('-').map(|part| part.parse().unwrap()).collect();
    let (year, month, day) = (part[0].into(), part[1], part[2]);
    let civil = Civil { year, month, day, hour, ..Civil::default() };
    from_local(&civil).unwrap().0
}

/// When the questions are asked.
pub fn now() -> i64 {
    moment("2026-12-23", 12)
}

impl Home {
    pub fn new(name: &str) -> Home {
        let path = std::env::temp_dir().join(format!("finding-home-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        let mut folders = Vec::new();
        for line in include_str!("../home.txt").lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.splitn(3, " | ");
            let path = path.join(fields.next().unwrap());
            let changed = moment(fields.next().unwrap(), 9);
            let text = fields.next().map(|text| text.replace(" | ", "\n"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            // What is no text begins with a byte that no text has.
            fs::write(&path, text.unwrap_or_else(|| "\0".to_owned())).unwrap();
            set_changed(&File::options().write(true).open(&path).unwrap(), changed);
            folders.extend(path.ancestors().skip(1).map(PathBuf::from));
        }
        for folder in folders.iter().filter(|folder| folder.starts_with(&path)) {
            set_changed(&File::open(folder).unwrap(), moment("2020-01-01", 9));
        }
        Home(path)
    }

    pub fn path(&self, name: &str) -> String {
        let path = if name.is_empty() { self.0.clone() } else { self.0.join(name) };
        path.to_str().unwrap().to_owned()
    }

    pub fn name(&self, path: &str) -> String {
        path[self.path("").len() + 1..].to_owned()
    }
}

fn set_changed(file: &File, seconds: i64) {
    file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds as u64)).unwrap();
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The questions of `questions.txt`.
pub fn questions() -> Vec<Asked> {
    let mut questions: Vec<Asked> = Vec::new();
    let lines = include_str!("../questions.txt").lines();
    for line in lines.filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if let Some(found) = line.strip_prefix("  ") {
            let last = questions.last_mut().unwrap();
            if found == "..." {
                last.more = true;
            } else {
                last.found.push(found.to_owned());
            }
            continue;
        }
        let (inside, line) = line.strip_prefix("* ").map_or((false, line), |rest| (true, rest));
        let (folder, typed) = match line.strip_prefix('@') {
            Some(rest) => rest.split_once(' ').unwrap(),
            None => ("", line),
        };
        let (typed, folder) = (typed.to_owned(), folder.to_owned());
        questions.push(Asked { typed, folder, inside, found: Vec::new(), more: false });
    }
    questions
}

impl Asked {
    /// Whether `found` is what is written down; if not, both.
    pub fn check(&self, found: &[String]) -> Result<(), String> {
        let is = if self.more {
            found.len() > self.found.len() && found.starts_with(&self.found)
        } else {
            found == self.found
        };
        if is {
            return Ok(());
        }
        let mut said = format!("{} finds\n", self.typed);
        for name in found.iter().take(self.found.len() + 6) {
            let _ = writeln!(said, "  {name}");
        }
        let _ = writeln!(said, "and not\n  {}", self.found.join("\n  "));
        Err(said)
    }
}
