// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files on their way into the hands of a program (ADR 1225): what may be
//! handed over at all, where the program finds it, and the descriptor that
//! comes with it.
//!
//! All of it looks at files, so it is done on a thread of its own
//! ([`tasks`](crate::tasks)). Which files a program may name at all is
//! settled before, by the [`service`](crate::service).

use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::Arc;

use file_job::files::{Files, Held, Kind, NoWay, reach, way_of_app};
use file_job::system::System;
use file_job::why::why;
use file_work::apps::{Answer, Handed, Refused};
use file_work::lines::grouped;
use file_work::said::{Group, Why};
use file_work::versions::is_store;
use file_work::wire::BESIDE_MAX;
use file_work::write::Saving;
use file_work::{is_in, join, split};
use sysapi::dir::{Dir, c_name};
use sysapi::fs::may_access;

use crate::bundled::Bundled;
use crate::checks::Checks;
use crate::documents::{COPIES, COPY, Common, copy, is_new, open_file};
use crate::hands::Entry;
use crate::saving::Saves;
use crate::tickets;
use crate::versions::Versions;
use crate::who::{App, AppKey, Who};

/// The most bytes the files have together that a program makes for one
/// ticket: what it shows and lets the person drag out of it, and no disk.
pub const MADE_MAX: u64 = 4 << 30;

/// What hands files over.
#[derive(Clone)]
pub struct Handing {
    /// What the apps have, and what they never get.
    pub common: Common,
    /// Who knows the apps.
    pub bundled: Arc<Bundled>,
    /// The earlier versions of files.
    pub versions: Versions,
    /// What puts texts into files that the person may not change.
    pub saves: Saves,
    /// What has a text looked at before it is a file.
    pub checks: Checks,
}

/// What a program is to have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wants {
    /// Files and folders.
    Any,
    /// Files.
    Files,
    /// A folder.
    Folder,
    /// Where to save a file, which need not be there.
    Place,
}

/// A file or folder that a program was handed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    /// The number an app has it by; none for a program outside a sandbox.
    pub number: Option<u64>,
    /// What was handed over.
    pub entry: Entry,
    /// Which file or folder in it is meant, if it is a folder; else empty.
    pub beneath: String,
    /// Whether what is meant is a folder.
    pub folder: bool,
    /// Whether the app gets a descriptor of it.
    pub opens: bool,
}

impl Given {
    /// `entry`, which a program has by `number`, or the file `beneath` it.
    #[must_use]
    pub fn of(number: Option<u64>, entry: Entry, beneath: String, opens: bool) -> Given {
        let folder = entry.folder && beneath.is_empty();
        Given { number, entry, beneath, folder, opens }
    }

    /// Its real path.
    fn place(&self) -> String {
        beneath(self.entry.place.clone(), &self.beneath)
    }

    /// Where the program finds it.
    #[must_use]
    pub fn path(&self) -> String {
        match self.number {
            Some(number) => beneath(self.entry.path(number), &self.beneath),
            None => self.place(),
        }
    }

    /// The number of whose file it is, if it is there and the person may not
    /// change it: one that they protected, one on a drive that can only be
    /// read, or somebody else's.
    fn protected(&self) -> Option<u32> {
        if self.entry.copy {
            return None;
        }
        let place = self.place();
        let (folder, name) = split(&place)?;
        let facts = reach(&System, folder).and_then(|folder| System.facts(&folder, name));
        let facts = facts.ok()??;
        let is_so = facts.kind == Kind::File && !may_access(Path::new(&place), libc::W_OK);
        is_so.then_some(facts.owner.0)
    }

    fn row(&self) -> Handed {
        Handed {
            path: self.path(),
            // Where docd keeps a copy is nobody's business.
            place: (self.number.is_some() && !self.entry.copy && !self.entry.in_place)
                .then(|| self.place()),
            folder: self.folder,
            change: self.entry.change,
            copy: self.entry.copy,
            descriptor: false,
            owner: None,
            saves: Saving::Freely,
        }
    }

    /// A descriptor for an app to read it by. `home` is the person's.
    fn read(&self, home: &str) -> Option<OwnedFd> {
        let place = self.place();
        // A folder, or a file that the person may not read, has none: the
        // app finds out at its path why.
        let (folder, name) = way_of_app(&System, &place, home).ok()?;
        open_file(&folder, name, false).ok().map(OwnedFd::from)
    }
}

/// The name of the account with this number.
fn called(account: u32) -> String {
    let user = sysapi::users::user_by_id(account).ok().flatten();
    user.map_or_else(|| account.to_string(), |user| user.name)
}

fn beneath(path: String, beneath: &str) -> String {
    if beneath.is_empty() { path } else { join(&path, beneath) }
}

fn failed(error: &io::Error) -> Refused {
    Refused::Failed(why(error))
}

impl Handing {
    /// What `file` is, for a program that [`Wants`] such a thing.
    ///
    /// # Errors
    ///
    /// Why no program is handed it.
    pub fn entry(&self, file: tickets::File, wants: Wants) -> Result<Entry, Refused> {
        let tickets::File { place, change, copy } = file;
        let denied = || Refused::Failed(Why::Denied);
        split(&place).ok_or_else(denied)?;
        let is_docds = is_in(&place, &self.common.state) || is_store(&place, &self.common.home);
        if !copy && is_docds {
            return Err(denied());
        }
        let (folder, name) = match way_of_app(&System, &place, &self.common.home) {
            Err(NoWay::Versions) => return Err(denied()),
            Err(NoWay::Failed(why)) => return Err(failed(&why)),
            Ok(way) => way,
        };
        let facts = System.facts(&folder, name);
        let folder = match (facts.map_err(|e| failed(&e))?.map(|facts| facts.kind), wants) {
            (Some(Kind::File), Wants::Any | Wants::Files | Wants::Place) | (None, Wants::Place) => {
                false
            }
            (Some(Kind::Folder), Wants::Any | Wants::Folder) => true,
            (Some(Kind::Special), _) => return Err(Refused::Failed(Why::Special)),
            // A link leads to nothing: what it would lead to was looked up
            // before.
            _ => return Err(Refused::Failed(Why::Missing)),
        };
        let used = (self.common.now)();
        Ok(Entry {
            place,
            folder,
            change,
            along: Vec::new(),
            used,
            copy,
            in_place: false,
            goes: false,
        })
    }

    /// Puts `files` into the hands of the program `to`.
    ///
    /// # Errors
    ///
    /// Why it gets none of them.
    pub fn give(
        &self,
        to: &Who,
        files: Vec<tickets::File>,
        wants: Wants,
    ) -> Result<Vec<Given>, Refused> {
        let entries: Result<Vec<Entry>, Refused> =
            files.into_iter().map(|file| self.entry(file, wants)).collect();
        let entries = entries?.into_iter().map(|entry| (entry, String::new())).collect();
        match to {
            // The ticket may be the app's own, for what it has already.
            Who::App(app) if wants == Wants::Any => {
                self.hand_own(&app.key, Some(app.run), entries, true)
            }
            Who::App(app) => {
                self.hand(&app.key, Some(app.run), entries, !matches!(wants, Wants::Place))
            }
            Who::Person(_) => Ok(theirs(entries)),
            Who::Unknown => Err(Refused::Unknown),
        }
    }

    /// Puts `entries`, each with which file in it is meant, into the hands
    /// of the app with this key. `run` is the run that asked for them, if
    /// one did.
    ///
    /// # Errors
    ///
    /// [`Refused::TooMany`].
    pub fn hand(
        &self,
        key: &AppKey,
        run: Option<u64>,
        entries: Vec<(Entry, String)>,
        opens: bool,
    ) -> Result<Vec<Given>, Refused> {
        let handed = entries.iter().map(|(entry, _)| entry.clone()).collect();
        let numbers = self.common.hands.hand(key, run, handed).ok_or(Refused::TooMany)?;
        let given = numbers.into_iter().zip(entries);
        let given =
            given.map(|(number, (entry, beneath))| Given::of(Some(number), entry, beneath, opens));
        Ok(given.collect())
    }

    /// The same for what an app may have asked for itself. What lies in a folder
    /// that it works in stays there for it, and goes when the folder is taken
    /// back: no list gets a second way to it.
    ///
    /// # Errors
    ///
    /// [`Refused::TooMany`].
    pub fn hand_own(
        &self,
        key: &AppKey,
        run: Option<u64>,
        entries: Vec<(Entry, String)>,
        opens: bool,
    ) -> Result<Vec<Given>, Refused> {
        let in_folder = |(entry, beneath): &(Entry, String)| {
            let place = self::beneath(entry.place.clone(), beneath);
            let has = self.common.hands.find(key, &place).filter(|_| !entry.copy)?;
            let folder = entry.folder && beneath.is_empty();
            Some(Given { folder, ..Given::of(Some(has.number), has.entry, has.beneath, opens) })
        };
        let has: Vec<_> = entries.iter().map(in_folder).collect();
        let new = entries.into_iter().zip(&has).filter(|(_, has)| has.is_none());
        let mut new =
            self.hand(key, run, new.map(|(entry, _)| entry).collect(), opens)?.into_iter();
        Ok(has.into_iter().filter_map(|has| has.or_else(|| new.next())).collect())
    }

    /// Takes that `app`, or a program outside a sandbox, opened `given`.
    pub fn are_used(&self, given: &[Given], app: Option<&str>) {
        let files = given.iter().filter(|given| !given.row().folder && !given.entry.copy);
        let places: Vec<String> = files.map(Given::place).collect();
        self.common.recents.used(&places, app, (self.common.now)());
    }

    /// Answers with `given`, each file's descriptor beside its row if `app`
    /// asked. `put` sends an answer, and says whether anybody still waits.
    pub fn tell(
        &self,
        app: Option<&App>,
        given: &[Given],
        mut put: impl FnMut(Answer, Vec<OwnedFd>) -> bool,
    ) {
        let size = |given: &&Given| given.path().len() + given.place().len();
        let groups = grouped(given.iter().collect(), size).into_iter();
        let groups = groups
            .flat_map(|group| group.chunks(BESIDE_MAX).map(<[&Given]>::to_vec).collect::<Vec<_>>());
        let mut groups = groups.peekable();
        loop {
            let group = groups.next().unwrap_or_default();
            let mut beside = Vec::new();
            let rows = group.into_iter().map(|given| {
                let mut row = given.row();
                if let Some(owner) = given.protected() {
                    row.change = false;
                    row.owner = (owner != sysapi::process::uid()).then(|| called(owner));
                }
                let saves = || {
                    if given.entry.change && !given.entry.copy && !row.folder {
                        self.saves.saving(&given.place())
                    } else {
                        Saving::Freely
                    }
                };
                let (Some(app), Some(number)) = (app, given.number) else {
                    row.saves = saves();
                    return row;
                };
                if given.opens
                    && let Some(descriptor) = given.read(&self.common.home)
                {
                    beside.push(descriptor);
                    row.descriptor = true;
                    row.saves = saves();
                    self.common.hands.is_open(app, number);
                }
                row
            });
            let rows = rows.collect();
            let more = groups.peek().is_some();
            if !put(Answer::Handed(Group { rows, more }), beside) || !more {
                break;
            }
        }
    }

    // Copies.

    /// Copies `from`, a file that a program made, for whoever brings the
    /// ticket it is for: a file called `name`. `app` is the one that made
    /// it, if one did, and `left` how many bytes such files may still have.
    ///
    /// # Errors
    ///
    /// Why there is no copy.
    pub fn copy(
        &self,
        name: &str,
        from: &File,
        app: Option<&App>,
        left: &mut u64,
    ) -> Result<tickets::File, Refused> {
        let is_name =
            !name.contains('/') && c_name(name).is_ok() && !matches!(name, "" | "." | "..");
        if !is_name || name.chars().any(char::is_control) {
            return Err(Refused::Failed(Why::Name));
        }
        let facts = System.facts_of(Held::File(from)).map_err(|e| failed(&e))?;
        if facts.kind != Kind::File {
            return Err(Refused::Failed(Why::Special));
        }
        let size = facts.seen.size;
        *left = left.checked_sub(size).ok_or(Refused::Failed(Why::TooLarge))?;
        let folder = format!("{}/{COPIES}/{COPY}{:08x}", self.common.state, System.random());
        let copied = make_folder(&folder)
            .and_then(|()| Dir::open(&folder))
            .and_then(|folder| System.create(&folder, name, 0o600))
            .and_then(|to| {
                copy(from, &to, size)?;
                app.inspect(|app| is_new(app, &to));
                Ok(())
            });
        if let Err(why) = copied {
            let _ = fs::remove_dir_all(&folder);
            return Err(failed(&why));
        }
        Ok(tickets::File { place: join(&folder, name), change: true, copy: true })
    }
}

fn make_folder(folder: &str) -> io::Result<()> {
    if let Some((above, _)) = split(folder) {
        DirBuilder::new().recursive(true).mode(0o700).create(above)?;
    }
    DirBuilder::new().mode(0o700).create(folder)
}

/// `entries` as a program outside a sandbox has them: where they are.
#[must_use]
pub fn theirs(entries: Vec<(Entry, String)>) -> Vec<Given> {
    let given = |(entry, beneath)| Given::of(None, entry, beneath, false);
    entries.into_iter().map(given).collect()
}
