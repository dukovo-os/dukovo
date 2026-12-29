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

use file_work::{join, lines, snapshots};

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
/// folders.
const KERNELS: [&str; 3] = ["/devices", "/kernel", "/processes"];

/// Where other computers and phones are. One that is there and does not
/// answer keeps everybody waiting who asks for a file of it, so a walk goes
/// there only if it begins there.
const FAR: [&str; 2] = ["/network", "/phones"];

/// Whether `path` is on another computer or a phone.
#[must_use]
pub fn is_far(path: &str) -> bool {
    FAR.iter().any(|far| file_work::is_in(path, far))
}

/// Reads the words inside files.
pub trait Inside {
    /// The text of the file `name` at `path`, or none when it has none or
    /// cannot be read.
    fn text(&mut self, path: &Path, name: &str) -> Option<String>;
}

/// What a walk found and how far it is, told after each few files, and
/// after each folder that cannot be read.
#[derive(Debug, Default)]
pub struct Step {
    /// The files that were found since the last step.
    pub rows: Vec<Row>,
    /// How many files and folders were looked at so far.
    pub seen: u64,
    /// The folder that could not be read, or not to its end.
    pub unlisted: Option<String>,
}

/// Where to look, and for what.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// The folder.
    pub folder: &'a str,
    /// Folders in it that are passed over, with all in them: somebody else
    /// looks there.
    pub without: &'a [String],
    /// Whether to look at what is hidden, too.
    pub hidden: bool,
    /// Which files are looked for.
    pub question: &'a Question,
    /// The time, in seconds from 1970.
    pub now: i64,
}

/// Looks for files as `look` says and gives them to `each`, which may end
/// the walk; inside them too, where `inside` can read them.
///
/// Returns the files whose names nearly fit, when none was found that does.
///
/// # Errors
///
/// When the folder cannot be read. One in it that cannot is told of as a
/// [`Step::unlisted`] and passed over.
pub fn walk<'a>(
    look: &Look<'a>,
    inside: Option<&'a mut dyn Inside>,
    each: &'a mut dyn FnMut(Step) -> ControlFlow<()>,
) -> io::Result<Vec<Row>> {
    let Look { folder, without, question, now, .. } = *look;
    let hidden = look.hidden || folder.split('/').any(|part| part.starts_with('.'));
    let mut walk = Walk {
        without,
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
            match fs::read_dir(&next) {
                Ok(entries) => break (next, entries),
                Err(_) => {
                    if walk.unlisted(next).is_break() {
                        return Ok(Vec::new());
                    }
                }
            }
        };
    }
}

/// How often it is said how far a walk is.
const SAYS_EVERY: Duration = Duration::from_millis(100);

/// What was found for one question, over all the folders that are looked
/// through for it.
#[derive(Debug, Default)]
pub struct Found {
    /// What there is to say at the end.
    pub done: Done,
    /// The files whose names nearly fit. They are of use only where nothing
    /// does, which is known at the end: [`Found::say_near`].
    pub near: Vec<Row>,
}

impl Found {
    /// Answers `find` for the folder of `look`, by a [`walk`] through it.
    /// `say` breaks once nobody waits for the answers any more.
    pub fn walk(
        &mut self,
        look: &Look<'_>,
        find: &Find,
        inside: &mut dyn Inside,
        say: &mut dyn FnMut(Answer) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let reads = find.inside == ReadsInside::All;
        let inside: Option<&mut dyn Inside> = if reads { Some(inside) } else { None };
        let (mut left, mut found) = (find.most as usize, 0);
        let mut said = Instant::now();
        let mut ends = ControlFlow::Continue(());
        let done = &mut self.done;
        let near = walk(look, inside, &mut |step| {
            if let Some(folder) = step.unlisted {
                unlisted(done, folder);
            }
            found += step.rows.len() as u64;
            let mut rows = step.rows;
            rows.truncate(left);
            left -= rows.len();
            if !rows.is_empty() || said.elapsed() >= SAYS_EVERY {
                said = Instant::now();
                ends = say_rows(rows, say);
                if ends.is_continue() {
                    let folder = look.folder.to_owned();
                    ends = say(Answer::Looking { folder, seen: step.seen });
                }
            }
            ends
        });
        self.done.found += found;
        match near {
            Ok(near) => self.near.extend(near),
            Err(_) => unlisted(&mut self.done, look.folder.to_owned()),
        }
        ends
    }

    /// Says what nearly fits, if nothing does.
    pub fn say_near(&mut self, say: &mut dyn FnMut(Answer) -> ControlFlow<()>) -> ControlFlow<()> {
        if self.done.found > 0 {
            return ControlFlow::Continue(());
        }
        let mut near = std::mem::take(&mut self.near);
        near.truncate(NEAR_MOST);
        self.done.found = near.len() as u64;
        say_rows(near, say)
    }
}

/// Counts `folder` among those that could not be read.
fn unlisted(done: &mut Done, folder: String) {
    done.unlisted += 1;
    done.first_unlisted.get_or_insert(folder);
}

/// Says `rows`, in as many answers as they need.
pub fn say_rows(rows: Vec<Row>, say: &mut dyn FnMut(Answer) -> ControlFlow<()>) -> ControlFlow<()> {
    lines::grouped(rows, Row::bytes).into_iter().try_for_each(|rows| say(Answer::Found(rows)))
}

struct Walk<'a> {
    /// The folders that are passed over.
    without: &'a [String],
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
        let mut is_cut = false;
        loop {
            // A name that is no text is passed over: nobody could type it.
            let together: Vec<Entry> = entries
                .by_ref()
                .take(TOGETHER)
                .filter_map(|entry| entry.map_err(|_| is_cut = true).ok())
                .filter_map(Entry::new)
                .collect();
            if together.is_empty() {
                return if is_cut {
                    self.unlisted(path.to_owned())
                } else {
                    ControlFlow::Continue(())
                };
            }
            self.seen += together.len() as u64;
            for entry in &together {
                let below = join(path, &entry.name);
                if entry.class == Class::Folder
                    && !entry.is_link()
                    && (self.enters_hidden || !entry.is_hidden())
                    && !KERNELS.contains(&below.as_str())
                    // These have copies of all that is there already.
                    && !snapshots::holds(&below)
                    && !FAR.contains(&below.as_str())
                    && !self.without.contains(&below)
                {
                    folders.push_back(below);
                }
            }
            self.look_at(path, together)?;
        }
    }

    /// Tells that not all of the folder at `path` could be read.
    fn unlisted(&mut self, path: String) -> ControlFlow<()> {
        (self.each)(Step { rows: Vec::new(), seen: self.seen, unlisted: Some(path) })
    }

    /// Looks at `entries` of the folder at `path`: at their names, and then
    /// inside those files that are not found by them. One that is found by
    /// its name is looked into only for words that must not be there.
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
                Some(why) => {
                    let row = self.row(path, entry, why);
                    rows.extend(row.filter(|row| !self.has_unwanted(row, entry)));
                }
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
        (self.each)(Step { rows, seen: self.seen, unlisted: None })?;
        if self.inside.is_none() {
            return ControlFlow::Continue(());
        }
        for number in rest {
            let row = self.look_inside(path, &entries[number], held.missing(number));
            self.found |= row.is_some();
            let rows = row.into_iter().collect();
            (self.each)(Step { rows, seen: self.seen, unlisted: None })?;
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
        let text = self.text(&row, entry)?;
        let held = self.wanted.held(&text)?;
        (held & missing == missing).then_some(row)
    }

    /// Whether a word is inside `entry` that must not be there, as far as
    /// files are looked into at all.
    fn has_unwanted(&mut self, row: &Row, entry: &Entry) -> bool {
        if self.wanted.unwanted.is_empty() {
            return false;
        }
        let text = self.text(row, entry);
        text.is_some_and(|text| self.wanted.held(&text).is_none())
    }

    /// The text inside `entry`, whose row this is.
    fn text(&mut self, row: &Row, entry: &Entry) -> Option<String> {
        // Reading what is no file, as a pipe, could wait forever.
        let is_file = entry.entry.file_type().is_ok_and(|kind| kind.is_file());
        if !is_file || !may_have_words(row.class, row.size) {
            return None;
        }
        self.inside.as_mut()?.text(Path::new(&row.path), &entry.name)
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
