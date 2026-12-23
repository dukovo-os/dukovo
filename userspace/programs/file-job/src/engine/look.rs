// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Looking into a folder for a person whom an administrator let look
//! (ADR 1222): what is in it by name, size and date, and nothing of what a
//! file holds.

use std::io;
use std::time::Duration;

use file_work::is_in;
use file_work::lines::grouped;
use file_work::plan::{Item, LOOK_SECONDS, Word};
use file_work::said::{Entry, Group, Report, Why};

use super::{Done, Halt, Job};
use crate::files::{Facts, Files, Kind};
use crate::talk::Talk;
use crate::why::why;

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Says what is in the folder of the first item, and in each beneath it
    /// that is asked for until the time is over.
    pub(super) fn look(&mut self, items: &[Item]) -> Done<()> {
        let Some(top) = items.first() else { return Ok(()) };
        self.say_folder(&top.path, top.seen.as_ref().map(|seen| (seen.dev, seen.ino)));
        let time = Duration::from_secs(LOOK_SECONDS);
        while let Some(rest) = time.checked_sub(self.talk.elapsed()) {
            match self.talk.hear(Some(rest)) {
                Some(Word::Stop) => return Err(Halt::Stopped),
                Some(Word::Look(folder)) if is_in(&folder, &top.path) => {
                    self.say_folder(&folder, None);
                }
                Some(Word::Look(path)) => {
                    self.talk.say(Report::NoFolder { path, why: Why::Denied });
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Says what is in the folder at `path`, if it is the one with the
    /// numbers `id`.
    fn say_folder(&mut self, path: &str, id: Option<(u64, u64)>) {
        // A folder may be another one each time.
        self.places.clear();
        let rows = match self.rows_of(path, id) {
            Ok(rows) => rows,
            Err(why) => {
                let path = path.to_owned();
                return self.talk.say(Report::NoFolder { path, why });
            }
        };
        let mut groups = grouped(rows, |row| 200 + row.name.len()).into_iter().peekable();
        loop {
            let rows = groups.next().unwrap_or_default();
            let more = groups.peek().is_some();
            let path = path.to_owned();
            self.talk.say(Report::Folder { path, rows: Group { rows, more } });
            if !more {
                break;
            }
        }
    }

    fn rows_of(&mut self, path: &str, id: Option<(u64, u64)>) -> Result<Vec<Entry>, Why> {
        let said = |e: io::Error| why(&e);
        let at = self.place(path).map_err(said)?;
        if id.is_some_and(|id| id != at.id) {
            return Err(Why::Changed);
        }
        let mut rows = Vec::new();
        for name in self.files.names(&at.folder).map_err(said)? {
            // What went since is not in it.
            if let Some(facts) = self.files.facts(&at.folder, &name).map_err(said)? {
                rows.push(entry(name, &facts));
            }
        }
        Ok(rows)
    }
}

fn entry(name: String, facts: &Facts) -> Entry {
    let kind = match facts.kind {
        Kind::File => libc::S_IFREG,
        Kind::Folder => libc::S_IFDIR,
        Kind::Link => libc::S_IFLNK,
        Kind::Special => 0,
    };
    Entry {
        name,
        mode: facts.mode | kind,
        size: facts.seen.size,
        modified: facts.seen.modified,
        owner: facts.owner,
    }
}
