// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's text in a file that the person may not change, by an
//! administrator's yes (ADR 1351), and the way back from it.
//!
//! The app names a file in its hands and says what that held when it read
//! it, and never a path. docd looks at the file with the person's own rights,
//! so it sends authd(8) no more than they can read. authd believes none of it
//! and looks again itself.
//!
//! A program outside a sandbox names a path. It has the person's own rights,
//! and could have docd put any file there as root by the same prompt (ADR
//! 1222), so it gets nothing here that it has not already.
//!
//! A prompt lies over everything else on the screen, so an app does not have
//! it for the asking. One question is open at a time for the whole person,
//! and an app whose questions they closed [`CLOSED_MAX`] times within
//! [`CLOSED_WITHIN`] opens no more until that is over. One that the app took
//! away itself counts as well: it could otherwise have a prompt come and go
//! without an end, or put another one under the person's hands as they type
//! their password. When an app says that
//! the person is asked already and there is no prompt, look for one on
//! another of their screens.
//!
//! **The way back** is the text that the file held. docd keeps the last few in
//! its memory and writes none down: they are the system's, and another file of
//! the person's is not the place for them. They are not among the acts that
//! Undo in the file manager goes through, which would ask for an
//! administrator there, for a thing that was done elsewhere.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File};
use std::io;
use std::os::fd::AsFd;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use file_job::files::{Facts, Files, Held, Kind, reach};
use file_job::system::System;
use file_job::why::{because, why};
use file_job::write::{hash, read};
use file_work::allow::Refused;
use file_work::places::unwritable;
use file_work::plan::Seen;
use file_work::said::Why;
use file_work::split;
use file_work::write::{AS_OWNER, Hash, Never, NoSave, Saving, TEXT_MAX, Write, Wrote};
use sysapi::fs::access;
use sysapi::memory::{MemoryFile, is_sealed};
use sysapi::process::uid;

use crate::authd::Authd;
use crate::who::{AppKey, Who};

/// How many questions of an app end without a yes before it asks no more.
const CLOSED_MAX: usize = 3;

/// For how long such a question counts.
const CLOSED_WITHIN: Duration = Duration::from_mins(10);

/// How many saves can be taken back at the most.
const BACK_MAX: usize = 20;

/// How many bytes the texts for that have together: three of the largest.
const BACK_BYTES: usize = 60 << 20;

/// Who has a text saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saver {
    /// The app; none for a program outside a sandbox. Those count as one:
    /// each could start another to ask in its place.
    pub key: Option<AppKey>,
    /// The number of its first process, at whose screen the prompt is.
    pub run: u64,
}

impl Saver {
    /// The one that `who` is, if anybody can say.
    #[must_use]
    pub fn of(who: &Who) -> Option<Saver> {
        Some(Saver { key: who.app().map(|app| app.key.clone()), run: who.run()? })
    }
}

/// A save that can be taken back.
#[derive(Debug)]
struct Done {
    /// Its number.
    act: u64,
    /// The app that saved, as in [`Saver`].
    key: Option<AppKey>,
    /// The file's real path.
    place: String,
    /// What was written.
    hash: Hash,
    /// What it held before.
    old: Vec<u8>,
}

#[derive(Debug, Default)]
struct State {
    /// Whether a question is open.
    is_asking: bool,
    /// When the questions of an app were closed, by the person or by its end.
    closed: BTreeMap<Option<AppKey>, VecDeque<Instant>>,
    /// The saves, the oldest first.
    done: VecDeque<Done>,
    /// The number of the last one.
    last: u64,
}

/// What puts texts into such files. Every thread that needs it has it.
#[derive(Clone, Debug)]
pub struct Saves {
    authd: Authd,
    /// The person's home.
    home: Arc<str>,
    state: Arc<Mutex<State>>,
}

/// The right to ask, which ends with it.
struct Turn<'a>(&'a Saves);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.state().is_asking = false;
    }
}

impl Saves {
    /// Those of the person with this `home`, whom `authd` asks.
    #[must_use]
    pub fn new(authd: Authd, home: &str) -> Saves {
        Saves { authd, home: home.into(), state: Arc::default() }
    }

    /// How the text of the file at `place`, which an app may change, can be
    /// saved.
    #[must_use]
    pub fn saving(&self, place: &str) -> Saving {
        let facts = facts(place, &self.home);
        let owner = facts.as_ref().ok().and_then(|facts| facts.as_ref().ok()).map(|f| f.owner.0);
        // A file of the person's own is replaced whatever its rights say.
        let is_theirs = || owner == Some(uid()) || access(Path::new(place), libc::W_OK);
        case(facts, is_theirs, is_administrator)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing that holds the lock can fail half way.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the text that `app` put into the memory file `text` over its
    /// file at `place`, if that still holds what the app read. `is_heard`
    /// says whether the app still waits: once it does not, the question goes.
    ///
    /// Gives the number to take it back by.
    ///
    /// # Errors
    ///
    /// Why the file is as it was.
    pub fn save(
        &self,
        app: &Saver,
        place: &str,
        was: &Hash,
        text: &File,
        is_heard: &dyn Fn() -> bool,
    ) -> Result<u64, NoSave> {
        let _turn = self.turn(&app.key, Instant::now())?;
        let text = sent(text)?;
        self.put(app, place, was, &text, false, is_heard)
    }

    /// Which file the save with this number wrote; none if `app` did none
    /// such, or it was too long ago.
    #[must_use]
    pub fn place(&self, app: &Saver, act: u64) -> Option<String> {
        let state = self.state();
        let done = state.done.iter().find(|done| done.act == act && done.key == app.key);
        done.map(|done| done.place.clone())
    }

    /// Puts back what the file of the save `act` of `app` held before, if it
    /// still holds what that wrote. This is a save too, with a number of its
    /// own.
    ///
    /// # Errors
    ///
    /// Why the file is as it was.
    pub fn back(&self, app: &Saver, act: u64, is_heard: &dyn Fn() -> bool) -> Result<u64, NoSave> {
        let _turn = self.turn(&app.key, Instant::now())?;
        let which = |done: &Done| done.act == act && done.key == app.key;
        let done = {
            let mut state = self.state();
            let at = state.done.iter().position(which).ok_or(NoSave::Changed)?;
            state.done.remove(at).ok_or(NoSave::Changed)?
        };
        let is_back = self.put(app, &done.place, &done.hash, &done.old, true, is_heard);
        if is_back.is_err() {
            self.keep(done);
        }
        is_back
    }

    /// Lets the app with this `key` ask, if no question is open and not too
    /// many of its own were closed.
    fn turn(&self, key: &Option<AppKey>, now: Instant) -> Result<Turn<'_>, NoSave> {
        let mut state = self.state();
        state.closed.retain(|_, closed| {
            closed.retain(|at| now.duration_since(*at) < CLOSED_WITHIN);
            !closed.is_empty()
        });
        let is_unwanted = state.closed.get(key).is_some_and(|closed| closed.len() >= CLOSED_MAX);
        if state.is_asking || is_unwanted {
            return Err(NoSave::Busy);
        }
        state.is_asking = true;
        Ok(Turn(self))
    }

    fn put(
        &self,
        app: &Saver,
        place: &str,
        was: &Hash,
        text: &[u8],
        back: bool,
        is_heard: &dyn Fn() -> bool,
    ) -> Result<u64, NoSave> {
        let (seen, old) = look(place, &self.home)?;
        if hash(&old) != *was {
            return Err(NoSave::Changed);
        }
        let failed = |error: io::Error| NoSave::Failed(why(&error));
        // A memory file of docd's own: the app has nothing of this one.
        let given = MemoryFile::sealed_with([text]).map_err(failed)?;
        let write = Write { path: place.to_owned(), seen, hash: *was, back };
        // The number of an app's first process, by which authd knows it, is
        // a process's.
        let program = u32::try_from(app.run).map_err(|_| NoSave::NoScreen)?;
        let line = self.authd.connect().map_err(failed)?;
        let wrote = line.write(program, write, given.as_fd(), is_heard);
        match wrote.map_err(|refused| self.refused(app, refused))? {
            Wrote::Done(_) => {
                self.state().closed.remove(&app.key);
                let (key, hash) = (app.key.clone(), hash(text));
                let act = {
                    let mut state = self.state();
                    state.last += 1;
                    state.last
                };
                self.keep(Done { act, key, place: place.to_owned(), hash, old });
                Ok(act)
            }
            Wrote::Not(why) => Err(why.into()),
        }
    }

    /// Keeps `done` for the way back, and lets the oldest go for it.
    fn keep(&self, done: Done) {
        let mut state = self.state();
        state.done.push_back(done);
        while state.done.len() > BACK_MAX
            || state.done.iter().map(|done| done.old.len()).sum::<usize>() > BACK_BYTES
        {
            state.done.pop_front();
        }
    }

    /// What the app hears of authd's no.
    fn refused(&self, app: &Saver, refused: Refused) -> NoSave {
        match refused {
            Refused::Canceled => {
                let mut state = self.state();
                state.closed.entry(app.key.clone()).or_default().push_back(Instant::now());
                NoSave::Canceled
            }
            Refused::NotAdministrator => NoSave::NotAdministrator,
            Refused::NoScreen => NoSave::NoScreen,
            Refused::Busy => NoSave::Busy,
            Refused::Kept { keeper, .. } => NoSave::Never(Never::Kept(keeper)),
            Refused::Changed => NoSave::Changed,
            Refused::TooLong => NoSave::Never(Never::TooLarge),
            Refused::Unclear(why) | Refused::Failed(why) => NoSave::Failed(Why::Other(why)),
            Refused::NotAllowed | Refused::NoPress | Refused::PersonOnly => {
                NoSave::Failed(Why::Other("authd took docd for another program".into()))
            }
        }
    }
}

/// The text in a memory file that an app sent, in memory of docd's own: the
/// app may still write to the one it sent, whatever its seals say.
///
/// # Errors
///
/// When it is longer than [`TEXT_MAX`], or no sealed memory file.
pub fn sent(text: &File) -> Result<Vec<u8>, NoSave> {
    let failed = |error: io::Error| NoSave::Failed(why(&error));
    if !is_sealed(text.as_fd()) {
        let why = "the text is in no sealed memory file".to_owned();
        return Err(NoSave::Failed(Why::Other(why)));
    }
    let size = text.metadata().map_err(failed)?.len();
    if size > TEXT_MAX {
        return Err(NoSave::Never(Never::TooLarge));
    }
    read(&System, text, size).map_err(failed)
}

/// What the file at `place` is, or why nobody writes into it, an
/// administrator neither. `home` is the person's.
fn facts(place: &str, home: &str) -> io::Result<Result<Facts, Never>> {
    if let Some(keeper) = unwritable(place, home) {
        return Ok(Err(Never::Kept(keeper)));
    }
    let (folder, name) = split(place).ok_or_else(|| because(Why::Missing))?;
    let folder = reach(&System, folder)?;
    let facts = System.facts(&folder, name)?.ok_or_else(|| because(Why::Missing))?;
    Ok(match facts.kind {
        Kind::Link => Err(Never::Link(System.target(&folder, name)?)),
        Kind::Folder | Kind::Special => Err(Never::Special),
        // It runs as its owner, whoever starts it, and is a program.
        Kind::File if facts.mode & AS_OWNER != 0 => Err(Never::Special),
        Kind::File if facts.links != 1 => Err(Never::Names),
        Kind::File if facts.seen.size > TEXT_MAX => Err(Never::TooLarge),
        Kind::File => Ok(facts),
    })
}

/// Reads the file at `place` with the person's rights, and says which it is.
fn look(place: &str, home: &str) -> Result<(Seen, Vec<u8>), NoSave> {
    let failed = |error: io::Error| NoSave::Failed(why(&error));
    let seen = facts(place, home).map_err(failed)?.map_err(NoSave::Never)?.seen;
    let (folder, name) = split(place).ok_or(NoSave::Never(Never::Special))?;
    let file = reach(&System, folder).and_then(|folder| System.open(&folder, name));
    let file = file.map_err(failed)?;
    let opened = System.facts_of(Held::File(&file)).map_err(failed)?.seen;
    if !opened.same_content(&seen) {
        return Err(NoSave::Changed);
    }
    let text = read(&System, &file, seen.size).map_err(failed)?;
    Ok((opened, text))
}

/// How a file can be saved that has these `facts`, by a person whom the
/// closures tell of: whether they own it or may write to it, and whether they
/// are an administrator.
fn case(
    facts: io::Result<Result<Facts, Never>>,
    is_theirs: impl FnOnce() -> bool,
    is_administrator: impl FnOnce() -> bool,
) -> Saving {
    // A file that cannot be looked at says why when it is saved.
    let Ok(facts) = facts else { return Saving::Freely };
    if is_theirs() {
        return Saving::Freely;
    }
    match facts {
        Err(never) => Saving::Never(never),
        Ok(_) if is_administrator() => Saving::AsAdministrator,
        Ok(_) => Saving::NotAdministrator,
    }
}

/// Whether the person is an administrator, by the account files. This is for
/// what an app shows: authd goes by its own look.
fn is_administrator() -> bool {
    let read = |file| fs::read_to_string(file).unwrap_or_default();
    let users = accounts::users(&read(accounts::PASSWD));
    let groups = accounts::groups(&read(accounts::GROUP));
    let me = uid();
    let person = users.entries().find(|user| user.uid == me);
    person.is_some_and(|person| accounts::is_admin(person, &groups))
}

#[cfg(test)]
mod tests;
