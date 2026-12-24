// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding files in folders that are in no index, by looking at every one.
//!
//! The folders are gone through from the top down, so what is near the
//! folder that was asked for is found first. What is hidden is passed over,
//! as the index does it, unless the question or the folder says it is
//! meant.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::ops::ControlFlow;
use std::path::Path;
use std::time::UNIX_EPOCH;

use file_work::join;

use crate::ask::Row;
use crate::class::Class;
use crate::lines::Wanted;
use crate::names::Names;
use crate::order::{Typed, Why};
use crate::question::{Fits, Question};
use crate::text::may_have_words;

/// How many names are looked at together. A folder with more is taken in
/// several pieces, so that its first files show soon.
const TOGETHER: usize = 2_000;

/// How many files are offered whose names only nearly fit.
const NEAR_MOST: usize = 100;

/// What stands at the top and holds no files of anybody: the kernel's
/// folders, and the copies of all that is there already.
const APART: [&str; 4] = ["/devices", "/kernel", "/processes", "/snapshots"];

/// Reads the words inside files.
pub trait Inside {
    /// The text of the file `name` at `path`, or none when it has none or
    /// cannot be read.
    fn text(&mut self, path: &Path, name: &str) -> Option<String>;
}

/// What a walk found and how far it is, told after each few files.
#[derive(Debug, Default)]
pub struct Step {
    /// The files that were found since the last step.
    pub rows: Vec<Row>,
    /// How many files and folders were looked at so far.
    pub seen: u64,
}

/// Looks for the files that fit `question` in `folder` and all that is in
/// it, and gives them to `each`, which may end the walk; inside them too,
/// where `inside` can read them. `now` is the time in seconds from 1970.
///
/// Returns the files whose names nearly fit, when none was found that does.
///
/// # Errors
///
/// When `folder` cannot be read. One in it that cannot is passed over.
pub fn walk<'a>(
    folder: &str,
    question: &'a Question,
    now: i64,
    inside: Option<&'a mut dyn Inside>,
    each: &'a mut dyn FnMut(Step) -> ControlFlow<()>,
) -> io::Result<Vec<Row>> {
    let hidden = folder.split('/').any(|part| part.starts_with('.'));
    let mut walk = Walk {
        typed: Typed::new(question),
        fits: question.fits(now),
        wanted: Wanted::new(question),
        inside,
        each,
        names: Names::default(),
        enters_hidden: hidden,
        finds_hidden: hidden || question.wanted().any(|word| word.text.starts_with('.')),
        seen: 0,
        found: false,
        near: Vec::new(),
    };
    let mut folders = VecDeque::new();
    let mut entries = fs::read_dir(folder)?;
    let mut folder = folder.to_owned();
    loop {
        if walk.folder(&folder, entries, &mut folders).is_break() {
            return Ok(Vec::new());
        }
        (folder, entries) = loop {
            let Some(next) = folders.pop_front() else {
                return Ok(if walk.found { Vec::new() } else { walk.near });
            };
            if let Ok(entries) = fs::read_dir(&next) {
                break (next, entries);
            }
        };
    }
}

struct Walk<'a> {
    typed: Typed,
    fits: Fits<'a>,
    wanted: Wanted,
    inside: Option<&'a mut dyn Inside>,
    each: &'a mut dyn FnMut(Step) -> ControlFlow<()>,
    /// The names that are looked at now.
    names: Names,
    /// Whether to look in hidden folders.
    enters_hidden: bool,
    /// Whether to find what is hidden.
    finds_hidden: bool,
    seen: u64,
    found: bool,
    near: Vec<Row>,
}

/// Something in a folder.
struct Entry {
    entry: DirEntry,
    name: String,
    class: Class,
}

impl Walk<'_> {
    /// Looks at what is in the folder at `path`, and notes in `folders`
    /// those that are.
    fn folder(
        &mut self,
        path: &str,
        mut entries: fs::ReadDir,
        folders: &mut VecDeque<String>,
    ) -> ControlFlow<()> {
        loop {
            // An entry that cannot be read is passed over, and so is a name
            // that is no text: nobody could type it.
            let together: Vec<Entry> = entries
                .by_ref()
                .take(TOGETHER)
                .filter_map(|entry| Entry::new(entry.ok()?))
                .collect();
            if together.is_empty() {
                return ControlFlow::Continue(());
            }
            self.seen += together.len() as u64;
            for entry in &together {
                let below = join(path, &entry.name);
                if entry.class == Class::Folder
                    && !entry.is_link()
                    && (self.enters_hidden || !entry.is_hidden())
                    && !APART.contains(&below.as_str())
                {
                    folders.push_back(below);
                }
            }
            self.look_at(path, together)?;
        }
    }

    /// Looks at `entries` of the folder at `path`: at their names, and then
    /// inside those files that are not found by them.
    fn look_at(&mut self, path: &str, mut entries: Vec<Entry>) -> ControlFlow<()> {
        entries.retain(|entry| self.finds_hidden || !entry.is_hidden());
        self.names.clear();
        for entry in &entries {
            self.names.add(&entry.name);
        }
        let held = self.typed.held(&self.names);
        let left_out = self.typed.left_out(&self.names);
        let is_left_out = |number: usize| left_out.as_ref().is_some_and(|out| out[number]);
        let mut rows = Vec::new();
        let mut rest = Vec::new();
        for (number, entry) in entries.iter().enumerate().filter(|(at, _)| !is_left_out(*at)) {
            match self.typed.why(&self.names, &held, number) {
                Some(why) => rows.extend(self.row(path, entry, why)),
                None => rest.push(number),
            }
        }
        self.found |= !rows.is_empty();
        if !self.found && self.near.len() < NEAR_MOST {
            for number in self.typed.near(&self.names) {
                if !is_left_out(number) && self.near.len() < NEAR_MOST {
                    self.near.extend(self.row(path, &entries[number], Why::Near));
                }
            }
        }
        (self.each)(Step { rows, seen: self.seen })?;
        if self.inside.is_none() {
            return ControlFlow::Continue(());
        }
        for number in rest {
            let row = self.look_inside(path, &entries[number], held.missing(number));
            self.found |= row.is_some();
            (self.each)(Step { rows: row.into_iter().collect(), seen: self.seen })?;
        }
        ControlFlow::Continue(())
    }

    /// The row of `entry`, if it fits the question in all but its words.
    fn row(&self, folder: &str, entry: &Entry, why: Why) -> Option<Row> {
        let about = entry.entry.metadata().ok()?;
        let class = entry.class;
        let size = if class == Class::Folder { 0 } else { about.len() };
        let changed = changed(&about);
        let fits = self.fits.holds((class, size, changed), || &entry.name);
        fits.then(|| Row { path: join(folder, &entry.name), class, size, changed, why, opened: 0 })
    }

    /// The row of `entry`, if the words that are `missing` in its name are
    /// inside it.
    fn look_inside(&mut self, folder: &str, entry: &Entry, missing: u16) -> Option<Row> {
        let row = self.row(folder, entry, Why::Inside)?;
        // Reading what is no file, as a pipe, could wait forever.
        let is_file = entry.entry.file_type().is_ok_and(|kind| kind.is_file());
        if !is_file || !may_have_words(row.class, row.size) {
            return None;
        }
        let text = self.inside.as_mut()?.text(Path::new(&row.path), &entry.name)?;
        let held = self.wanted.held(&text)?;
        (held & missing == missing).then_some(row)
    }
}

impl Entry {
    fn new(entry: DirEntry) -> Option<Entry> {
        let name = entry.file_name().into_string().map_err(|_: OsString| ()).ok()?;
        let kind = entry.file_type().ok()?;
        // A link to a folder shows as one, and is not followed.
        let is_folder = kind.is_dir()
            || kind.is_symlink() && fs::metadata(entry.path()).is_ok_and(|about| about.is_dir());
        let class = if is_folder { Class::Folder } else { Class::of(&name) };
        Some(Entry { entry, name, class })
    }

    fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    fn is_link(&self) -> bool {
        self.entry.file_type().is_ok_and(|kind| kind.is_symlink())
    }
}

/// When a file was changed, in seconds from 1970.
#[must_use]
pub fn changed(about: &Metadata) -> i64 {
    let Ok(changed) = about.modified() else { return 0 };
    match changed.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_secs()).map_or(i64::MIN, |it| -it),
    }
}

#[cfg(test)]
mod tests;
