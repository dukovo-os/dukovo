// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work on files that AI clients ask for.
//!
//! It is docd's, as the person's own is: the same jobs, the same Undo and
//! the same Trash, with the client's name on each. What goes to docd is
//! made of the files as they are at that moment, so work never falls on
//! another file than the one the person said yes to. No name is ever taken
//! from another file, and nothing asks for an administrator: where the
//! person may not, the client hears so. docd also hears which app the client
//! is, if it is one, and puts nothing among the files that this app has.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use std::{fs, io};

use dukui::Progress;
use dukui::prelude::*;
use file_kit::list::{Item, hidden_in, in_full, is_hidden};
use file_kit::naming;
use file_kit::places::Places;
use file_kit::reach::{Beyond, above};
use file_kit::work::{Docd, Failure, Jobs, Step, jobs, words};
use file_work::archive::{Format, Pack};
use file_work::ask::{Client, End, Items, Refusal, Row, Saying, State, Work};
use file_work::names::Names;
use file_work::plan::{Act, Item as Planned};
use file_work::said::{How, Left, Why};
use file_work::{apps as hands, is_in, join, split};

use super::looks::{self, Desk, beyond, count};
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
    /// Its name, or that of the folder with it that was asked for.
    pub name: Quoted,
    /// Why.
    pub why: String,
}

/// What became of the work.
#[derive(Clone, Debug, Default, PartialEq, QueryValue)]
pub struct ClientDone {
    /// What was made, moved or renamed.
    pub files: Vec<ClientMade>,
    /// How many more were, for which the answer has no room: the lists have
    /// them.
    pub more: u32,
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
    /// The client, unless it is none.
    pub client: Option<Client>,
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

/// A file that an errand is about, as it is now.
struct Taken {
    id: FileId,
    path: String,
    item: Item,
}

/// A folder in which something gets a name.
struct Place {
    folder: String,
    /// What tells the folder from another, as docd wants to hear it.
    id: Option<(u64, u64)>,
    /// The names that it hides.
    hides: HashSet<String>,
}

impl Place {
    /// The folder at `folder`.
    fn at(folder: &str) -> Result<Place, Text> {
        let item = in_full(folder).ok_or_else(|| t!("atlas-client-changed"))?;
        let id = looks::seen(&item).map(|seen| (seen.dev, seen.ino));
        Ok(Place { folder: folder.to_owned(), id, hides: hidden_in(folder) })
    }

    /// The item of something new called `name` in it.
    fn new_one(&self, name: &str) -> Planned {
        Planned { free: true, into: self.id, ..Planned::going("", join(&self.folder, name)) }
    }
}

/// The words for a client on why a file was left as it is.
pub fn why_left(why: &Why) -> Text {
    match why {
        Why::Denied => t!("atlas-client-administrator"),
        // The system's own words may name the file, which would reach a
        // model as Atlas's.
        Why::Other(_) => t!("atlas-client-fails"),
        why => words::why(why),
    }
}

/// The words for a client on why docd does not do it.
pub fn refused(failure: &Failure, places: &Places) -> Text {
    match failure {
        Failure::App(hands::Refused::Failed(why)) => why_left(why),
        Failure::Refused(Refusal::Handed(_)) => t!("atlas-client-handed"),
        failure => words::refused(failure, places),
    }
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
        if done.files.is_empty() && done.more == 0 {
            if let Some(why) = end.left.first().map(|left| &left.why) {
                return Err(why_left(why));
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
                let place = self.folder(*folder)?;
                self.check_name(name, &place)?;
                let item = place.new_one(name);
                Ok(Plan::of(Act::MakeFolder, vec![Subject { id: None, item }]))
            }
            Errand::Rename { file, name } => {
                let (path, row) = self.desk.itself(*file)?;
                let folder = split(&path).map_or("/", |(folder, _)| folder);
                self.check_name(name, &Place::at(folder)?)?;
                let mut item = row.planned("", Some(join(folder, name)));
                (item.path, item.free) = (path, true);
                Ok(Plan::of(Act::Rename, vec![Subject { id: Some(*file), item }]))
            }
            Errand::Copy { files, folder } => self.send(Act::Copy, files, *folder),
            Errand::Move { files, folder } => self.send(Act::Move, files, *folder),
            Errand::Trash { files } => {
                let subjects = self.taken(files)?.into_iter().map(|Taken { id, path, item }| {
                    let item = Planned { path, ..item.planned("", None) };
                    Subject { id: Some(id), item }
                });
                Ok(Plan::of(Act::Trash, subjects.collect()))
            }
            Errand::PutBack { files } => {
                let subjects = each(files)?.into_iter().map(|id| {
                    let known = self.desk.numbers().find(id);
                    let known = known.ok_or_else(|| t!("atlas-client-no-number"))?;
                    let was = known.thrown.ok_or_else(|| t!("atlas-client-not-in-trash"))?;
                    self.desk.reach.way_back(&was.from).map_err(|why| beyond(&why))?;
                    // To where the card said, and that very file: another may
                    // have its name in the Trash by now.
                    let seen = known.seen.ok_or_else(|| t!("atlas-client-changed"))?;
                    let item = Planned::going(known.path, was.from);
                    let item = Planned { free: true, seen: Some(seen), ..item };
                    Ok(Subject { id: Some(id), item })
                });
                Ok(Plan::of(Act::PutBack, subjects.collect::<Result<_, Text>>()?))
            }
            Errand::Compress { files, name } => self.pack(files, name),
        }
    }

    /// The files of an errand, each once.
    fn taken(&self, files: &[FileId]) -> Result<Vec<Taken>, Text> {
        let home = self.desk.reach.home().map_err(|why| beyond(&why))?;
        let taken = each(files)?.into_iter().map(|id| {
            let (path, item) = self.desk.itself(id)?;
            // With it would go all the hidden things that it is made for.
            if path == home {
                return Err(t!("atlas-client-home"));
            }
            Ok(Taken { id, path, item })
        });
        let taken = taken.collect::<Result<Vec<_>, Text>>()?;
        let paths: HashSet<&str> = taken.iter().map(|taken| &*taken.path).collect();
        if taken.iter().any(|taken| above(&taken.path).any(|folder| paths.contains(folder))) {
            return Err(t!("atlas-client-in-another"));
        }
        Ok(taken)
    }

    /// The folder `id`, in which something gets a name.
    fn folder(&self, id: FileId) -> Result<Place, Text> {
        let (path, item) = self.desk.itself(id)?;
        if !item.is_folder() {
            let error = io::Error::from(io::ErrorKind::NotADirectory);
            return Err(beyond(&Beyond::Fails(error)));
        }
        Place::at(&path)
    }

    /// `files` on their way into the folder `into`.
    fn send(&self, act: Act, files: &[FileId], into: FileId) -> Result<Plan, Text> {
        let place = self.folder(into)?;
        let mut plan = Plan::of(act, Vec::new());
        for Taken { id, path, item } in self.taken(files)? {
            let (from, name) = split(&path).ok_or_else(|| t!("atlas-client-outside"))?;
            let why = if plan.act == Act::Move && from == place.folder {
                Some(t!("atlas-client-there"))
            } else {
                is_hidden(name, &place.hides).then(|| t!("atlas-client-hides"))
            };
            if let Some(why) = why {
                let why = why.in_english();
                plan.left.push(ClientLeft { name: Quoted::new(name), why });
                continue;
            }
            let there = Some(join(&place.folder, name));
            let item = Planned { free: true, into: place.id, ..item.planned("", there) };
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
        let files = self.taken(files)?;
        let first = files.first().and_then(|first| split(&first.path));
        let place = Place::at(first.map_or("/", |(folder, _)| folder))?;
        self.check_name(&name, &place)?;
        let archive = place.new_one(&name);
        let subjects = files.into_iter().map(|Taken { id, path, item }| {
            let item = item.planned("", archive.to.clone());
            let item = Planned { path, into: archive.into, free: true, ..item };
            Subject { id: Some(id), item }
        });
        Ok(Plan::of(Act::Pack(pack), subjects.collect()))
    }

    /// Whether a file in `place` may be called `name`: a client gives no
    /// name that is hidden there, since the person would not see the file.
    fn check_name(&self, name: &str, place: &Place) -> Result<(), Text> {
        if name.starts_with('.') && !matches!(name, "." | "..") {
            return Err(t!("atlas-client-dot"));
        }
        if place.hides.contains(name) {
            return Err(t!("atlas-client-hides"));
        }
        naming::wrong(name, self.names).map_or(Ok(()), Err)
    }

    /// Asks docd and waits until the work has ended. It is stopped once the
    /// client gave up its call. Once the person stopped every client it is
    /// paused, and its row asks them whether it goes on.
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
                Some(Step::Refused(failure)) => return Err(refused(&failure, &self.places)),
                Some(Step::Lost) => return Err(words::lost()),
                Some(Step::GoesOn | Step::Names { .. } | Step::Locked { .. }) | None => {}
            }
            let Some(number) = job else { continue };
            while let Some(news) = news.wait(Duration::ZERO) {
                jobs.hear(news);
            }
            if progress.is_held() {
                self.docd.tell(number, Saying::Pause);
                return Err(t!("atlas-client-stopped"));
            } else if progress.is_canceled() {
                if !std::mem::replace(&mut stops, true) {
                    self.docd.tell(number, Saying::Stop);
                }
            } else if let Some(row) = jobs.get(number) {
                tell(row, progress);
            }
        }
    }

    /// What the client hears of the work that ended as `end`, with the
    /// numbers following the files.
    fn done(&self, act: &Act, subjects: &[Subject], end: &End) -> ClientDone {
        let left = end.left.iter().filter_map(|left| self.left(subjects, left));
        // Many files in one folder may be left out for one reason.
        let mut told = HashSet::new();
        let left = left.filter(|(of, left)| told.insert((*of, left.why.clone())));
        let left = left.map(|(_, left)| left).collect();
        let stopped = end.ended.how == How::Stopped;
        // Something in a folder may be left out, and the folder is there.
        let was_left: HashSet<&str> = end.left.iter().map(|left| &*left.path).collect();
        let whole = subjects.iter().filter(|subject| !was_left.contains(&*subject.item.path));
        let (files, more) = match act {
            Act::Move | Act::Rename | Act::PutBack | Act::Trash => self.went(act, whole, end),
            _ => {
                let files = self.made(end);
                let of = if *act == Act::Copy && !stopped { whole.count() } else { 0 };
                (files, count(of.saturating_sub(end.made.len())))
            }
        };
        ClientDone { files, more, left, stopped }
    }

    /// What the client hears of `left`: which of `subjects` it is or is in,
    /// with the path of that one. What is in a folder may be hidden, so it has
    /// no name here.
    fn left<'a>(&self, subjects: &'a [Subject], left: &Left) -> Option<(&'a str, ClientLeft)> {
        let holds = |path: &str| !path.is_empty() && is_in(&left.path, path);
        let goes_to = |subject: &&Subject| subject.item.to.as_deref().is_some_and(holds);
        let subject = subjects.iter().find(|subject| holds(&subject.item.path));
        let subject = subject.or_else(|| subjects.iter().find(goes_to)).or(subjects.first())?;
        // Something that is only made now has no place that it comes from.
        let Planned { path, to, .. } = &subject.item;
        let path = if path.is_empty() { to.as_deref().unwrap_or_default() } else { path };
        let known = subject.id.and_then(|id| self.desk.numbers().find(id));
        let name = known.as_ref().map_or_else(|| name_of(path), Known::name);
        let why = why_left(&left.why);
        let why = if left.path == path { why } else { t!("atlas-client-left-in", why = why) };
        Some((path, ClientLeft { name: Quoted::new(name), why: why.in_english() }))
    }

    /// Where `act` put `subjects`, each under the number that it had, and how
    /// many more went somewhere that docd had no room to say.
    fn went<'a>(
        &self,
        act: &Act,
        subjects: impl Iterator<Item = &'a Subject>,
        end: &End,
    ) -> (Vec<ClientMade>, u32) {
        let went = end.went.iter().map(|went| (&*went.from, &*went.to));
        let went: HashMap<&str, &str> = went.collect();
        let (mut files, mut more) = (Vec::new(), 0);
        for (id, was) in subjects.filter_map(|subject| Some((subject.id?, &*subject.item.path))) {
            let Some(&path) = went.get(was) else {
                // Work that was stopped leaves files where they were.
                more += u32::from(fs::symlink_metadata(was).is_err());
                continue;
            };
            let thrown = (*act == Act::Trash).then(|| Thrown { from: was.to_owned() });
            let now = looks::known(path.to_owned(), in_full(path).as_ref());
            let now = Known { thrown, ..now };
            files.push(ClientMade { file: id, name: Quoted::new(now.name()) });
            self.desk.numbers().moved(id, now);
        }
        (files, more)
    }

    /// The new things that the work made, each with a number of its own.
    fn made(&self, end: &End) -> Vec<ClientMade> {
        let files = end.made.iter().filter_map(|path| {
            let row = in_full(path)?;
            let file = self.desk.give(path.clone(), &row);
            Some(ClientMade { file, name: Quoted::new(&*row.name) })
        });
        files.collect()
    }
}

/// `files`, each once, if they are neither none nor too many.
fn each(files: &[FileId]) -> Result<Vec<FileId>, Text> {
    match files.len() {
        0 => return Err(t!("atlas-client-no-files")),
        1..=FILES => {}
        _ => return Err(t!("atlas-client-too-many", most = FILES)),
    }
    let mut seen = HashSet::new();
    Ok(files.iter().copied().filter(|id| seen.insert(*id)).collect())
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
