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
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use file_work::{join, lines};

use crate::ask::{Answer, Done, Find, Inside as ReadsInside, Row};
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

/// Where other computers and phones are. One that is there and does not
/// answer keeps everybody waiting who asks for a file of it.
const FAR: [&str; 2] = ["/network", "/phones"];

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
        finds_hidden: hidden || question.finds_hidden(),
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

/// How often it is said how far a walk is.
const SAYS_EVERY: Duration = Duration::from_millis(100);

/// Answers `find` for one `folder` that is in no index, by a [`walk`]
/// through it, and counts in `done` what it found. `say` breaks once nobody
/// waits for the answers any more.
pub fn answer(
    folder: &str,
    find: &Find,
    now: i64,
    inside: &mut dyn Inside,
    done: &mut Done,
    say: &mut dyn FnMut(Answer) -> ControlFlow<()>,
) -> ControlFlow<()> {
    done.walked.push(folder.to_owned());
    let reads = find.inside == ReadsInside::All;
    let inside: Option<&mut dyn Inside> = if reads { Some(inside) } else { None };
    let (mut left, mut found) = (find.most as usize, 0);
    let mut said = Instant::now();
    let mut ends = ControlFlow::Continue(());
    let near = walk(folder, &find.question, now, inside, &mut |step| {
        found += step.rows.len() as u64;
        let mut rows = step.rows;
        rows.truncate(left);
        left -= rows.len();
        if !rows.is_empty() || said.elapsed() >= SAYS_EVERY {
            said = Instant::now();
            ends = say_rows(rows, say);
            if ends.is_continue() {
                ends = say(Answer::Looking { folder: folder.to_owned(), seen: step.seen });
            }
        }
        ends
    });
    done.found += found;
    ends?;
    // What nearly fits is of use only where nothing does.
    match near {
        Ok(near) if done.found == 0 => {
            done.found += near.len() as u64;
            say_rows(near, say)
        }
        // A folder that cannot be read has nothing to find in it.
        _ => ControlFlow::Continue(()),
    }
}

/// Says `rows`, in as many answers as they need.
pub fn say_rows(rows: Vec<Row>, say: &mut dyn FnMut(Answer) -> ControlFlow<()>) -> ControlFlow<()> {
    lines::grouped(rows, Row::bytes).into_iter().try_for_each(|rows| say(Answer::Found(rows)))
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
        let is_folder = kind.is_dir() || kind.is_symlink() && leads_to_folder(&entry.path());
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

/// Whether the link at `path` leads to a folder. One that leads to another
/// computer or a phone is not asked.
#[must_use]
pub fn leads_to_folder(path: &Path) -> bool {
    let is_far = |path: &Path| FAR.iter().any(|far| path.starts_with(far));
    let may_ask = is_far(path) || target(path).is_some_and(|target| !is_far(&target));
    may_ask && fs::metadata(path).is_ok_and(|about| about.is_dir())
}

/// Where the link at `path` leads, going by its words alone.
fn target(path: &Path) -> Option<PathBuf> {
    let to = path.parent()?.join(fs::read_link(path).ok()?);
    let mut target = PathBuf::new();
    for part in to.components() {
        match part {
            Component::ParentDir => drop(target.pop()),
            Component::CurDir => {}
            part => target.push(part),
        }
    }
    Some(target)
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
