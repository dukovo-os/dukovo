// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What becomes of the clients' work once the person stopped them (ADR 1271):
//! it goes on, or it stops for good and the settings that they changed are put
//! back.
//!
//! The settings programs note who changed what ([`settings_file::lately`]),
//! and actionsd says by which key each client is noted. [`After`] keeps since
//! when each of them works. As the person stops them, a thread
//! ([`notes`]) looks up what they changed since, and what clients changed that
//! worked before windowd was started, which the notes alone know. authd is told
//! that an administrator's job of theirs waits ([`ClientsWork`]). If there is
//! anything of either, a card asks; if not, there is nothing to ask.
//!
//! The card is the desktop's own, so a lock hides it, and it asks again after
//! the unlock. Nobody answering leaves the clients stopped; Stop again, or the
//! row in their list, brings the question back.
//!
//! **When it misbehaves.** No question comes: the notes are in
//! `~/.local/state/settings-file/changed.json`, each with the client's key,
//! and windowd's log says where they could not be read. A client's changes
//! are missing from it: compare the times of its notes with when it began,
//! which is its first call after [`PAUSE`] without one.

use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use accounts::request::ClientsWork;
use settings_file::lately::{Back, PAUSE};
use sysapi::time::monotonic_ns;

use crate::cards::{Answer, Id, Owner, Place, Sheet, Told};
use crate::log;
use crate::shell::Shell;
use notes::{Found, Notes, Since, Task};

mod notes;
#[cfg(test)]
mod tests;
mod words;

/// How many clients are kept that worked: twice as many as may act at once.
/// The one that did nothing for the longest makes room.
const WORKED_MOST: usize = 2 * window_protocols::consent::CLIENTS_MOST;

/// How much before a client is named its first change may be noted, in
/// seconds: actionsd says who acts as it hands on the call.
const EARLIER: u64 = 2;

/// A client that works, or did.
#[derive(Debug)]
struct Worked {
    /// Its number, while it acts.
    number: u32,
    /// By what the settings programs note its changes.
    key: String,
    name: String,
    /// When its work began, in seconds since 1970.
    began: u64,
    /// Since when it does nothing.
    rested: Option<u64>,
}

/// What a client changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Changes {
    /// What it is called.
    pub name: String,
    /// The settings that can go back, from what to what.
    pub backs: Vec<Back>,
}

/// How far the question is.
#[derive(Debug, Default)]
enum Stage {
    /// Nothing is asked.
    #[default]
    Nothing,
    /// The clients are stopped, and what they changed is looked up.
    Looks,
    /// The clients are stopped, and this can go back.
    Asks {
        found: Vec<Changes>,
        /// The card that asks, while it waits or shows.
        card: Option<Id>,
        /// Whether the card is to come.
        due: bool,
    },
}

/// What the clients did that can go on or go back.
#[derive(Debug, Default)]
pub struct After {
    /// The person's home folder, once windowd serves a person.
    home: Option<PathBuf>,
    worked: Vec<Worked>,
    stage: Stage,
    /// The clients that the last Stop ended, whose work the question is about.
    stopped: Vec<Since>,
    /// How many of authd's jobs wait for the person's answer.
    waits: usize,
    /// What authd is to be told.
    says: Vec<ClientsWork>,
    notes: Option<Notes>,
    /// Cards that say what became of putting back, whose one button closes
    /// them.
    said: Vec<Id>,
    /// Cards that say what the client of a name did, which lead on to its log.
    shows: Vec<(Id, String)>,
}

/// The time, in seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl After {
    /// The client `number`, called `name`, whose changes are noted by `key`,
    /// works from `now` on. A pause of less than [`PAUSE`] is part of its
    /// work.
    pub fn works(&mut self, number: u32, (key, name): (&str, &str), now: u64) {
        let began = now.saturating_sub(EARLIER);
        if let Some(known) = self.worked.iter_mut().find(|worked| worked.key == key) {
            if known.rested.is_some_and(|rested| now.saturating_sub(rested) > PAUSE) {
                known.began = began;
            }
            (known.number, known.rested) = (number, None);
            name.clone_into(&mut known.name);
            return;
        }
        if self.worked.len() >= WORKED_MOST {
            // The longest at rest is the least, and None, one that works, is
            // never taken for it.
            let rested = self.worked.iter().enumerate().filter_map(|(at, w)| Some((w.rested?, at)));
            let Some((_, longest)) = rested.min() else { return };
            self.worked.remove(longest);
        }
        let (key, name) = (key.to_owned(), name.to_owned());
        self.worked.push(Worked { number, key, name, began, rested: None });
    }

    /// The client `number` does nothing more from `now` on.
    pub fn rests(&mut self, number: u32, now: u64) {
        let its = self.worked.iter_mut().filter(|worked| worked.number == number);
        its.for_each(|worked| worked.rested = worked.rested.or(Some(now)));
    }

    /// No client does anything from `now` on: actionsd is gone.
    pub fn all_rest(&mut self, now: u64) {
        self.worked.iter_mut().for_each(|worked| worked.rested = worked.rested.or(Some(now)));
    }

    /// The clients whose work a Stop at `now` ends, and since when it goes.
    fn at_work(&self, now: u64) -> Vec<Since> {
        let works = |rested: Option<u64>| rested.is_none_or(|at| now.saturating_sub(at) <= PAUSE);
        let its = self.worked.iter().filter(|worked| works(worked.rested));
        its.map(|worked| Since {
            key: worked.key.clone(),
            name: worked.name.clone(),
            began: worked.began,
        })
        .collect()
    }

    /// Whether the changes of the client `number`, which acts or did a moment
    /// ago, are known by a key.
    pub fn knows(&self, number: u32) -> bool {
        self.home.is_some() && self.worked.iter().any(|worked| worked.number == number)
    }

    /// The client `number`, for all that it ever changed.
    fn ever(&self, number: u32) -> Option<Since> {
        let its = self.worked.iter().find(|worked| worked.number == number)?;
        Some(Since { key: its.key.clone(), name: its.name.clone(), began: 0 })
    }

    /// Has the thread do `task`. Returns whether it will.
    fn ask(&mut self, task: Task) -> bool {
        let Some(home) = &self.home else { return false };
        if self.notes.is_none() {
            match Notes::start(home.clone()) {
                Ok(notes) => self.notes = Some(notes),
                Err(err) => {
                    log::say(&format!("clients: nobody can look up what they changed: {err}"));
                    return false;
                }
            }
        }
        self.notes.as_ref().is_some_and(|notes| notes.ask(task))
    }

    /// Whether there is something to ask: if so, whether a setting can go
    /// back.
    pub fn can_ask(&self) -> Option<bool> {
        let Stage::Asks { found, .. } = &self.stage else { return None };
        (!found.is_empty() || self.waits > 0).then_some(!found.is_empty())
    }

    /// Brings the question that nobody answered to the person again.
    pub fn ask_again(&mut self) {
        if let Stage::Asks { card: None, due, .. } = &mut self.stage {
            *due = true;
        }
    }
}

/// What the person chose on a card of these.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Chose {
    /// Nothing that has anything done.
    Nothing,
    GoOn,
    PutBack,
    /// To see the log of the client of this name.
    Log(String),
}

impl After {
    /// What the person chose, as `told` became of the card `id`: None if it is
    /// none of these. An answer that comes as the screen is `locked` is
    /// nobody's, and the question comes again.
    fn told(&mut self, id: Id, told: Told, locked: bool) -> Option<Chose> {
        if let Some(at) = self.said.iter().position(|said| *said == id) {
            if told != Told::Shown {
                self.said.remove(at);
            }
            return Some(Chose::Nothing);
        }
        if let Some(at) = self.shows.iter().position(|(shows, _)| *shows == id) {
            if told == Told::Shown {
                return Some(Chose::Nothing);
            }
            let (_, client) = self.shows.remove(at);
            let opens = matches!(told, Told::Answered(answer) if answer.button == words::LOG);
            return Some(if opens && !locked { Chose::Log(client) } else { Chose::Nothing });
        }
        let Stage::Asks { card, due, .. } = &mut self.stage else { return None };
        if *card != Some(id) {
            return None;
        }
        if told == Told::Shown {
            return Some(Chose::Nothing);
        }
        *card = None;
        *due = locked;
        let Told::Answered(Answer { button, .. }) = told else { return Some(Chose::Nothing) };
        match button {
            _ if locked => Some(Chose::Nothing),
            words::GO_ON => Some(Chose::GoOn),
            words::PUT_BACK => {
                self.stage = Stage::Nothing;
                self.says.push(ClientsWork::Ends);
                self.waits = 0;
                Some(Chose::PutBack)
            }
            _ => Some(Chose::Nothing),
        }
    }
}

impl Shell {
    /// The clients were stopped: authd holds what an administrator allowed
    /// them, and the person is asked what becomes of their work.
    pub(super) fn ask_after_stop(&mut self) {
        let after = &mut self.consents.after;
        after.says.push(ClientsWork::Waits);
        match after.stage {
            Stage::Nothing => {
                after.waits = 0;
                after.stopped = after.at_work(now());
                let looks = after.ask(Task::Stopped(after.stopped.clone()));
                after.stage = if looks {
                    Stage::Looks
                } else {
                    Stage::Asks { found: Vec::new(), card: None, due: true }
                };
            }
            Stage::Looks => {}
            Stage::Asks { .. } => after.ask_again(),
        }
    }

    /// The clients go on: nothing is left to ask, and what waited goes on.
    pub(super) fn go_on_after_stop(&mut self) {
        let after = &mut self.consents.after;
        after.says.push(ClientsWork::GoesOn);
        after.waits = 0;
        if let Stage::Asks { card: Some(card), .. } = std::mem::take(&mut after.stage) {
            self.cards.end_of(monotonic_ns(), card);
        }
    }

    /// authd says that `waits` jobs of the clients' wait for the answer.
    pub fn work_waits(&mut self, waits: usize) {
        let after = &mut self.consents.after;
        if std::mem::replace(&mut after.waits, waits) == waits {
            return;
        }
        if let Stage::Asks { found, card: Some(card), .. } = &after.stage {
            if found.is_empty() && waits == 0 {
                self.cards.end_of(monotonic_ns(), *card);
                after.stage = Stage::Nothing;
            } else {
                let sheet = words::question(found, waits);
                self.cards.change(self.windows.dress(), *card, sheet);
            }
        } else if waits > 0 {
            after.ask_again();
        }
    }

    /// Takes what the thread found, and asks at `now_ns` what is to be asked.
    pub fn settle_after(&mut self, now_ns: u64) {
        let after = &mut self.consents.after;
        let (found, ended) = match &mut after.notes {
            Some(notes) => notes.take(),
            None => (Vec::new(), false),
        };
        if ended {
            after.notes = None;
        }
        for found in found {
            match found {
                Found::Stopped(found, stopped) => {
                    let after = &mut self.consents.after;
                    if matches!(after.stage, Stage::Looks) {
                        after.stopped = stopped;
                        after.stage = Stage::Asks { found, card: None, due: true };
                    }
                }
                Found::Back(back) => {
                    let sheet = words::went_back(&back);
                    self.say_of_clients(now_ns, sheet);
                }
                Found::Last(name, last) => {
                    let sheet = words::did(&name, &last);
                    let id = self.cards.ask(now_ns, Owner::Desktop, Place::Next, sheet);
                    self.consents.after.shows.push((id, name));
                }
                Found::NoLast(name) => {
                    self.say_of_clients(now_ns, words::nothing_back(&name));
                }
            }
        }
        let after = &mut self.consents.after;
        if ended && matches!(after.stage, Stage::Looks) {
            after.stage = Stage::Asks { found: Vec::new(), card: None, due: true };
        }
        let asks = after.can_ask().is_some();
        if let Stage::Asks { found, card: card @ None, due } = &mut after.stage
            && *due
            && asks
        {
            let sheet = words::question(found, after.waits);
            let id = self.cards.ask(now_ns, Owner::Desktop, Place::Next, sheet);
            self.cards.is_the_persons(id);
            *card = Some(id);
            *due = false;
        }
    }

    /// Shows the person what the client `number` changed in its last go.
    pub fn show_last_of(&mut self, number: u32) {
        self.ask_of_last(number, Task::Last);
    }

    /// Puts back what the client `number` changed in its last go, as the
    /// person chose, and says what went back.
    pub fn put_last_back(&mut self, number: u32) {
        self.ask_of_last(number, Task::PutLastBack);
    }

    fn ask_of_last(&mut self, number: u32, task: fn(Since) -> Task) {
        let after = &mut self.consents.after;
        // It may have gone while the list was open.
        let Some(client) = after.ever(number) else { return };
        if !after.ask(task(client)) {
            let sheet = words::went_back(&Err("nothing can look it up".to_owned()));
            self.say_of_clients(monotonic_ns(), sheet);
        }
    }

    /// Shows the person `sheet`, whose one button closes it.
    fn say_of_clients(&mut self, now_ns: u64, sheet: Sheet) {
        let id = self.cards.ask(now_ns, Owner::Desktop, Place::Next, sheet);
        self.consents.after.said.push(id);
    }

    /// `told` became of the card `id`. Returns whether it is one of these.
    pub fn after_told(&mut self, id: Id, told: Told) -> bool {
        let locked = self.consents.locked;
        let after = &mut self.consents.after;
        let Some(chose) = after.told(id, told, locked) else { return false };
        match chose {
            Chose::Nothing => {}
            Chose::GoOn => self.let_clients_go_on(),
            Chose::Log(client) => self.sessions.open_log(Some(&client)),
            Chose::PutBack => {
                // Looked up anew: a call that was at work as the clients were
                // stopped may have changed something since.
                let stopped = std::mem::take(&mut after.stopped);
                if !stopped.is_empty() && !after.ask(Task::PutBack(stopped)) {
                    let sheet = words::went_back(&Err("nothing can look it up".to_owned()));
                    self.say_of_clients(monotonic_ns(), sheet);
                }
            }
        }
        self.changed.windows = true;
        true
    }
}

/// What the event loop has of it.
impl After {
    /// The settings and their notes are in the home folder `home`.
    pub fn keep(&mut self, home: PathBuf) {
        self.home = Some(home);
    }

    /// What authd is to be told since this was asked last.
    pub fn take_says(&mut self) -> Vec<ClientsWork> {
        std::mem::take(&mut self.says)
    }

    /// What to wait on for what the thread finds.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.notes.as_ref().map(Notes::waited_on)
    }
}
