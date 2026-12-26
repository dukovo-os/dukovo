// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work on files that AI clients ask for.
//!
//! It is docd's, as the person's own is: the same jobs, the same Undo and
//! the same Trash, with the client's name on each. What goes to docd is
//! made of the files as they are at that moment, so work never falls on
//! another file than the one the person said yes to. No name is ever taken
//! from another file, and nothing asks for an administrator: where the
//! person may not, the client hears so.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dukui::Progress;
use dukui::prelude::*;
use file_kit::list::in_full;
use file_kit::naming;
use file_kit::places::Places;
use file_kit::work::{Docd, Failure, Jobs, Step, jobs, wait_for, words};
use file_work::archive::{Format, Pack};
use file_work::ask::{End, Items, Row, Saying, State, Work};
use file_work::names::Names;
use file_work::plan::{Act, Item as Planned};
use file_work::said::{How, Why};
use file_work::{join, split};

use super::looks::{Desk, PATIENCE};
use super::numbers::{FileId, Known, Thrown};

/// How many files one call takes at the most.
pub const FILES: usize = 200;
/// How often it is looked at how far a job is.
const LOOK: Duration = Duration::from_millis(250);

/// What a client asks to have done.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    /// A folder is made in another.
    NewFolder {
        /// The other.
        folder: FileId,
        /// The name of the new one.
        name: String,
    },
    /// A file gets another name.
    Rename {
        /// The file.
        file: FileId,
        /// The name.
        name: String,
    },
    /// Files are copied into a folder.
    Copy {
        /// The files.
        files: Vec<FileId>,
        /// The folder.
        folder: FileId,
    },
    /// Files are moved into a folder.
    Move {
        /// The files.
        files: Vec<FileId>,
        /// The folder.
        folder: FileId,
    },
    /// Files are put in the Trash.
    Trash {
        /// The files.
        files: Vec<FileId>,
    },
    /// Files in the Trash go back to where they were.
    PutBack {
        /// The files.
        files: Vec<FileId>,
    },
    /// Files are packed into a ZIP file beside the first of them.
    Compress {
        /// The files.
        files: Vec<FileId>,
        /// The name of the ZIP file.
        name: String,
    },
}

/// Something that work made, or where it is now.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientMade {
    /// Its number.
    pub file: FileId,
    /// Its name, which has a number behind it where the name was taken.
    pub name: Quoted,
}

/// Something that was left as it is.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientLeft {
    /// Its name.
    pub name: Quoted,
    /// Why.
    pub why: String,
}

/// What became of the work.
#[derive(Clone, Debug, Default, PartialEq, QueryValue)]
pub struct ClientDone {
    /// What was made, moved or renamed.
    pub files: Vec<ClientMade>,
    /// What was left as it is.
    pub left: Vec<ClientLeft>,
    /// Whether the person stopped it before it was done.
    pub stopped: bool,
}

/// Who does it, on a thread that waits for docd.
pub struct Worker {
    /// What clients reach, and the numbers of files.
    pub desk: Desk,
    /// The docd that does it.
    pub docd: Docd,
    /// Gets the number of docd's job once the work takes a while, before its
    /// progress is told.
    pub job: Arc<AtomicU64>,
    /// What the client is called, unless it is none.
    pub client: Option<String>,
    /// The words for the places.
    pub places: Places,
    /// The names that the drive takes on which something gets a new one.
    pub names: Names,
}

/// One of the files that an errand is about.
struct Subject {
    /// Its number; none for what is only made now.
    id: Option<FileId>,
    item: Planned,
}

/// What docd is asked for.
struct Plan {
    act: Act,
    subjects: Vec<Subject>,
    /// What needs no work, or cannot be done.
    left: Vec<ClientLeft>,
}

fn why_left(why: &Why) -> String {
    let words = match why {
        Why::Denied => t!("atlas-client-administrator"),
        // The system's own words may name the file.
        Why::Other(_) => t!("atlas-client-fails"),
        why => words::why(why),
    };
    words.in_english()
}

fn name_of(path: &str) -> &str {
    split(path).map_or(path, |(_, name)| name)
}

impl Plan {
    fn of(act: Act, subjects: Vec<Subject>) -> Plan {
        Plan { act, subjects, left: Vec::new() }
    }
}

impl Worker {
    /// Has `errand` done and waits for it, while `progress` hears how far it
    /// is.
    ///
    /// # Errors
    ///
    /// Why nothing of it was done.
    pub fn do_it(&self, errand: &Errand, progress: &Progress) -> Result<ClientDone, Text> {
        let Plan { act, subjects, left } = self.plan(errand)?;
        if subjects.is_empty() {
            return Ok(ClientDone { left, ..ClientDone::default() });
        }
        let items = subjects.iter().map(|subject| subject.item.clone()).collect();
        let end = self.wait(act.clone(), items, progress)?;
        let mut done = self.done(&act, &subjects, &end);
        done.left.extend(left);
        if done.files.is_empty() {
            if let Some(why) = end.left.first().map(|left| &left.why) {
                return Err(Text::data(&why_left(why)));
            }
            if done.stopped {
                return Err(t!("atlas-client-stopped"));
            }
        }
        Ok(done)
    }

    fn plan(&self, errand: &Errand) -> Result<Plan, Text> {
        match errand {
            Errand::NewFolder { folder, name } => {
                let folder = self.desk.folder(*folder)?;
                let mut item = self.into(&folder, name)?;
                item.path = String::new();
                Ok(Plan::of(Act::MakeFolder, vec![Subject { id: None, item }]))
            }
            Errand::Rename { file, name } => {
                let (path, row) = self.desk.find(*file)?;
                let folder = split(&path).map_or("/", |(folder, _)| folder);
                self.check_name(name)?;
                let mut item = row.planned("", Some(join(folder, name)));
                (item.path, item.free) = (path, true);
                Ok(Plan::of(Act::Rename, vec![Subject { id: Some(*file), item }]))
            }
            Errand::Copy { files, folder } => self.send(Act::Copy, files, *folder),
            Errand::Move { files, folder } => self.send(Act::Move, files, *folder),
            Errand::Trash { files } => {
                let subjects = each(files)?.iter().map(|&id| {
                    let (path, row) = self.desk.find(id)?;
                    let item = Planned { path, ..row.planned("", None) };
                    Ok(Subject { id: Some(id), item })
                });
                Ok(Plan::of(Act::Trash, subjects.collect::<Result<_, Text>>()?))
            }
            Errand::PutBack { files } => {
                let subjects = each(files)?.iter().map(|&id| {
                    let known = self.desk.numbers().find(id);
                    let known = known.ok_or_else(|| t!("atlas-client-no-number"))?;
                    let was = known.thrown.ok_or_else(|| t!("atlas-client-not-in-trash"))?;
                    if !self.desk.reach.reached_before(&was.from) {
                        return Err(t!("atlas-client-hidden"));
                    }
                    let item = Planned { free: true, ..Planned::new(known.path) };
                    Ok(Subject { id: Some(id), item })
                });
                Ok(Plan::of(Act::PutBack, subjects.collect::<Result<_, Text>>()?))
            }
            Errand::Compress { files, name } => self.pack(files, name),
        }
    }

    /// `files` on their way into the folder `into`.
    fn send(&self, act: Act, files: &[FileId], into: FileId) -> Result<Plan, Text> {
        let folder = self.desk.folder(into)?;
        let to = self.into(&folder, "x")?.into;
        let mut plan = Plan::of(act, Vec::new());
        for &id in each(files)? {
            let (path, row) = self.desk.find(id)?;
            let (from, name) = split(&path).ok_or_else(|| t!("atlas-client-outside"))?;
            if plan.act == Act::Move && from == folder {
                let why = t!("atlas-client-there").in_english();
                plan.left.push(ClientLeft { name: Quoted::new(name), why });
                continue;
            }
            let there = Some(join(&folder, name));
            let item = Planned { free: true, into: to, ..row.planned("", there) };
            plan.subjects.push(Subject { id: Some(id), item: Planned { path, ..item } });
        }
        Ok(plan)
    }

    /// `files` on their way into a ZIP file called `name`.
    fn pack(&self, files: &[FileId], name: &str) -> Result<Plan, Text> {
        let ending = Format::Zip.ending();
        let has_it = name.to_ascii_lowercase().ends_with(ending);
        let name = if has_it { name.to_owned() } else { format!("{name}{ending}") };
        let pack = Pack { format: Format::Zip, locked: false, password: None, throw: false };
        let mut plan = Plan::of(Act::Pack(pack), Vec::new());
        let mut archive = None;
        for &id in each(files)? {
            let (path, row) = self.desk.find(id)?;
            let folder = split(&path).map_or("/", |(folder, _)| folder);
            let archive = match &archive {
                Some(archive) => archive,
                None => archive.insert(self.into(folder, &name)?),
            };
            let item = Planned { into: archive.into, free: true, ..row.planned("", None) };
            let item = Planned { path, to: archive.to.clone(), ..item };
            plan.subjects.push(Subject { id: Some(id), item });
        }
        Ok(plan)
    }

    /// The item of something new called `name` in `folder`.
    fn into(&self, folder: &str, name: &str) -> Result<Planned, Text> {
        self.check_name(name)?;
        let row = in_full(folder).ok_or_else(|| t!("atlas-client-changed"))?;
        let seen = row.facts.as_ref().and_then(|facts| facts.seen);
        Ok(Planned {
            free: true,
            into: seen.map(|seen| (seen.dev, seen.ino)),
            ..Planned::going("", join(folder, name))
        })
    }

    /// Whether a file may be called `name`: a client gives no hidden name,
    /// which the person would not see.
    fn check_name(&self, name: &str) -> Result<(), Text> {
        if name.starts_with('.') && !matches!(name, "." | "..") {
            return Err(t!("atlas-client-dot"));
        }
        naming::wrong(name, self.names).map_or(Ok(()), Err)
    }

    /// Asks docd and waits until the work has ended. It is stopped once the
    /// client gave up its call.
    fn wait(&self, act: Act, items: Vec<Planned>, progress: &Progress) -> Result<End, Text> {
        let (mut news, mut jobs) = (self.docd.jobs(), Jobs::default());
        let mut steps = self.docd.work(Work {
            act,
            items: Items { items, more: false },
            check: false,
            ledger: None,
            client: self.client.clone(),
        });
        let (mut job, mut stops) = (None, false);
        loop {
            match steps.wait(LOOK) {
                Some(Step::Job(number)) => {
                    self.job.store(number, Ordering::Relaxed);
                    job = Some(number);
                }
                Some(Step::Ended(end)) => {
                    // The client was told what was left out: nobody needs a
                    // row that says it.
                    if let Some(job) = job.filter(|_| !end.left.is_empty()) {
                        self.docd.tell(job, Saying::Seen);
                    }
                    return Ok(*end);
                }
                Some(Step::Refused(failure)) => return Err(self.refused(&failure)),
                Some(Step::Lost) => return Err(words::lost()),
                Some(Step::GoesOn | Step::Names { .. } | Step::Locked { .. }) | None => {}
            }
            let Some(number) = job else { continue };
            while let Some(news) = news.wait(Duration::ZERO) {
                jobs.hear(news);
            }
            if progress.is_canceled() {
                if !std::mem::replace(&mut stops, true) {
                    self.docd.tell(number, Saying::Stop);
                }
            } else if let Some(row) = jobs.get(number) {
                tell(row, progress);
            }
        }
    }

    fn refused(&self, failure: &Failure) -> Text {
        words::refused(failure, &self.places)
    }

    /// What the client hears of the work that ended as `end`, with the
    /// numbers following the files.
    fn done(&self, act: &Act, subjects: &[Subject], end: &End) -> ClientDone {
        let left = end.left.iter().map(|left| {
            let subject = subjects.iter().find(|subject| subject.item.path == left.path);
            let known = subject.and_then(|subject| self.desk.numbers().find(subject.id?));
            let name = known.as_ref().map_or_else(|| name_of(&left.path), Known::name);
            ClientLeft { name: Quoted::new(name), why: why_left(&left.why) }
        });
        let left = left.collect();
        // Something in a folder may be left out, and the folder is there.
        let was_left =
            |subject: &&Subject| !end.left.iter().any(|left| left.path == subject.item.path);
        let whole: Vec<&Subject> = subjects.iter().filter(was_left).collect();
        let files =
            if *act == Act::Trash { self.thrown(&whole) } else { self.made(act, &whole, end) };
        ClientDone { files, left, stopped: end.ended.how == How::Stopped }
    }

    /// What `act` made of `subjects`, or where they are now.
    fn made(&self, act: &Act, subjects: &[&Subject], end: &End) -> Vec<ClientMade> {
        // Each path is that of one file, in their order, unless the work was
        // stopped, made something new or packed them all into one.
        let follow = matches!(act, Act::Move | Act::Rename | Act::PutBack)
            && subjects.len() == end.made.len();
        let files = end.made.iter().enumerate().filter_map(|(at, path)| {
            let row = in_full(path)?;
            let id = subjects.get(at).filter(|_| follow).and_then(|subject| subject.id);
            let id = match id {
                Some(id) => {
                    let seen = row.facts.as_ref().and_then(|facts| facts.seen);
                    self.desk.numbers().moved(id, Known::at(path, seen));
                    id
                }
                None => self.desk.give(path.clone(), &row),
            };
            Some(ClientMade { file: id, name: Quoted::new(&*row.name) })
        });
        files.collect()
    }

    /// The `subjects` that are in the Trash now, where docd has each under a
    /// name of its own.
    fn thrown(&self, subjects: &[&Subject]) -> Vec<ClientMade> {
        // Work that was stopped leaves files where they were, and the Trash
        // may have an older one of the same path.
        let is_gone = |subject: &&&Subject| fs::symlink_metadata(&subject.item.path).is_err();
        let gone: Vec<&&Subject> = subjects.iter().filter(is_gone).collect();
        if gone.is_empty() {
            return Vec::new();
        }
        let trash = wait_for(self.docd.trashed(), PATIENCE);
        let trash = trash.and_then(Result::ok).unwrap_or_default();
        let files = gone.iter().filter_map(|subject| {
            let (id, path) = (subject.id?, &subject.item.path);
            let of_it = trash.iter().filter(|trashed| trashed.from.as_ref() == Some(path));
            let last = of_it.max_by(|a, b| a.when.cmp(&b.when))?;
            let thrown = Some(Thrown { from: path.clone() });
            let known = Known { path: last.at.clone(), seen: None, thrown };
            let made = ClientMade { file: id, name: Quoted::new(known.name()) };
            self.desk.numbers().moved(id, known);
            Some(made)
        });
        files.collect()
    }
}

/// `files`, if they are neither none nor too many, nor one in another.
fn each(files: &[FileId]) -> Result<&[FileId], Text> {
    match files.len() {
        0 => Err(t!("atlas-client-no-files")),
        1..=FILES => Ok(files),
        _ => Err(t!("atlas-client-too-many", most = FILES)),
    }
}

/// Says how far the job is that `row` shows. The name of the file it is at
/// is not told: it would reach a model as Atlas's own words.
fn tell(row: &Row, progress: &Progress) {
    let words = match &row.state {
        State::Before(_) | State::Held { .. } | State::Paused => t!("atlas-client-waits"),
        State::Waiting => t!("atlas-client-queued"),
        _ => {
            let (done, of) =
                row.progress.as_ref().map_or((0, 0), |progress| (progress.done, progress.of));
            t!("atlas-client-progress", done = done, of = of)
        }
    };
    match jobs::progress(row) {
        Some(far) => progress.report(f64::from(far), words),
        None => progress.report_text(words),
    }
}
