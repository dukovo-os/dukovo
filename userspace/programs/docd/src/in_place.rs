// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders that an app works in at their own paths (ADR 1471).
//!
//! docd puts nothing into an app's view: the app's runner made that, and
//! alone can. So docd opens the folder that the person chose, through no link,
//! and hands the descriptor to the runner on the connection by which that
//! brought the files of the run ([`Manage::Documents`]). The runner looks
//! whether the folder is one that an app may have, attaches it, and says so.
//! Only then is it in the list of what the app has ([`crate::hands`]).
//!
//! A folder is not in the app's view at its next start. The app asks for it
//! again, which goes the same way without a question, so that one which holds
//! keys by then is refused; until then docd does nothing for the app in there
//! either. When a folder is taken back, each runner of the app ends it, since
//! what an app has open stays open. For the same reason one that the app gives
//! back is on its list until the app has ended.
//!
//! A docd that is started again hears from each runner which folders are in
//! the app's view ([`Manage::WorksIn`]), and has the app end for one that is
//! not on the list.
//!
//! When an app is told that its folder is refused and the person cannot see
//! why, the runner has said the file's name on its standard error.
//!
//! [`Manage::Documents`]: file_work::apps::Manage::Documents
//! [`Manage::WorksIn`]: file_work::apps::Manage::WorksIn

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use file_job::why::why;
use file_work::apps::{Answer, IN_PLACE_PATH_MAX, InPlace, NotInPlace, Refused, Step};
use file_work::ask::{self, Answered};
use sysapi::dir::Dir;

use crate::desk::Conn;
use crate::outbox::Outbox;
use crate::who::{App, AppKey};

/// How long a runner has to answer. It looks through a folder for 30 seconds
/// at the most.
const ANSWERS_WITHIN: Duration = Duration::from_secs(40);

/// How long a folder waits for the runner to be done with others. An app may
/// ask for all that it has at once as it starts.
const TURN_WITHIN: Duration = Duration::from_secs(300);

/// How long a runner has to end its app. It gives the app two seconds to end
/// by itself, two more to what is stopped then, and six to its children with
/// less, which are apart from it.
const ENDS_WITHIN: Duration = Duration::from_secs(15);

/// The runners of the apps that run now.
#[derive(Clone, Debug, Default)]
pub struct Runners(Arc<(Mutex<Table>, Condvar)>);

#[derive(Debug, Default)]
struct Table {
    runs: BTreeMap<u64, Runner>,
    /// The number of what a runner was asked last.
    last: u64,
    /// What runners were asked and have not answered, or nobody has heard yet.
    asked: BTreeMap<u64, Asked>,
}

/// The runner of one app that runs.
#[derive(Debug)]
struct Runner {
    app: AppKey,
    /// The request it brought the files of the run by, which what it is asked
    /// goes under.
    request: (Conn, u32),
    outbox: Arc<Outbox>,
    /// Whether it is at a folder: it does one at a time.
    is_busy: bool,
}

/// What a runner was asked.
#[derive(Debug)]
struct Asked {
    run: u64,
    said: Option<Result<(), NotInPlace>>,
}

impl Runners {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, table: MutexGuard<'a, Table>, time: Duration) -> MutexGuard<'a, Table> {
        self.0.1.wait_timeout(table, time).unwrap_or_else(PoisonError::into_inner).0
    }

    /// Takes that the runner of `app` brought its files by `request`, and hears
    /// what is put into `outbox`: first that docd has them.
    pub fn begins(&self, app: &App, request: (Conn, u32), outbox: Arc<Outbox>) {
        // Both under the lock: what the runner is asked comes after this
        // answer, and what it or the app says by it finds the run here.
        let mut table = self.table();
        outbox.put(&Answered { id: request.1, answer: ask::Answer::App(Answer::Ok) });
        let runner = Runner { app: app.key.clone(), request, outbox, is_busy: false };
        table.runs.insert(app.run, runner);
    }

    /// The app and the run whose runner has the connection `conn`.
    #[must_use]
    pub fn at(&self, conn: Conn) -> Option<(AppKey, u64)> {
        let table = self.table();
        let (run, runner) = table.runs.iter().find(|(_, runner)| runner.request.0 == conn)?;
        Some((runner.app.clone(), *run))
    }

    /// Takes that the run is over.
    pub fn ended(&self, run: u64) {
        self.table().runs.remove(&run);
        self.0.1.notify_all();
    }

    /// Takes what came by the connection `from` as the answer to `number`. It
    /// counts only from the runner that was asked.
    pub fn said(&self, from: Conn, number: u64, said: Result<(), NotInPlace>) {
        let mut table = self.table();
        let Table { runs, asked, .. } = &mut *table;
        if let Some(asked) = asked.get_mut(&number)
            && runs.get(&asked.run).is_some_and(|runner| runner.request.0 == from)
        {
            asked.said = Some(said);
            self.0.1.notify_all();
        }
    }

    /// Has the run `run` end if it has the folder `place`, and waits for
    /// nothing.
    pub fn ends_for(&self, run: u64, place: &str) {
        let mut table = self.table();
        let ask = |number| Answer::TakenBack { number, path: place.to_owned() };
        if let Some(number) = Runners::put(&mut table, run, ask, Vec::new()) {
            table.asked.remove(&number);
        }
    }

    /// Puts the question that `ask` makes of its number to the runner of `run`,
    /// and gives the number. None if there is no such runner.
    fn put(
        table: &mut Table,
        run: u64,
        ask: impl FnOnce(u64) -> Answer,
        beside: Vec<OwnedFd>,
    ) -> Option<u64> {
        table.last += 1;
        let number = table.last;
        let runner = table.runs.get(&run)?;
        let answer = ask::Answer::App(ask(number));
        let id = runner.request.1;
        runner.outbox.put_with(&Answered { id, answer }, beside).then(|| {
            table.asked.insert(number, Asked { run, said: None });
            number
        })
    }

    /// Waits until `number` was answered, and gives what was said. None if the
    /// run ended first, or the time did.
    fn hear(&self, number: u64, until: Instant) -> Option<Result<(), NotInPlace>> {
        let mut table = self.table();
        loop {
            let asked = table.asked.get(&number)?;
            let left = until.saturating_duration_since(Instant::now());
            if asked.said.is_some() || !table.runs.contains_key(&asked.run) || left.is_zero() {
                return table.asked.remove(&number)?.said;
            }
            table = self.wait(table, left);
        }
    }

    /// Has the runner of `app` do `step` with the folder `place`.
    ///
    /// # Errors
    ///
    /// Why the app cannot have it.
    pub fn does(&self, app: &App, place: &str, step: Step) -> Result<(), Refused> {
        self.does_within(app, place, step, ANSWERS_WITHIN)
    }

    /// The same, for which the runner has `time` from when it is asked.
    fn does_within(
        &self,
        app: &App,
        place: &str,
        step: Step,
        time: Duration,
    ) -> Result<(), Refused> {
        if !app.in_place {
            return Err(Refused::NotAllowed);
        }
        let folder = open(place)?;
        let until = Instant::now() + TURN_WITHIN;
        let mut table = self.table();
        loop {
            let runner = table.runs.get_mut(&app.run);
            let runner = runner.ok_or(Refused::InPlace(NotInPlace::AtTerminal))?;
            if !runner.is_busy {
                runner.is_busy = true;
                break;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Refused::Busy);
            }
            table = self.wait(table, left);
        }
        let ask = |number| Answer::InPlace(InPlace { number, path: place.to_owned(), step });
        let number = Runners::put(&mut table, app.run, ask, vec![folder]);
        drop(table);
        let until = Instant::now() + time;
        let said = number.and_then(|number| self.hear(number, until));
        if said.is_none() && step == Step::Attach {
            // It may still do so, and nobody would know that the app has it.
            self.ends_for(app.run, place);
        }
        if let Some(runner) = self.table().runs.get_mut(&app.run) {
            runner.is_busy = false;
        }
        self.0.1.notify_all();
        said.unwrap_or(Err(NotInPlace::Failed)).map_err(Refused::InPlace)
    }

    /// Has every run of the app with this ID end that has one of the folders
    /// `places` in its view, and waits until they have. False if one of them
    /// may still run: its runner says so, or does not answer.
    #[must_use]
    pub fn take_back(&self, app: &str, places: &[String]) -> bool {
        let mut table = self.table();
        let runs = table.runs.iter().filter(|(_, runner)| runner.app.id == app);
        let runs: Vec<u64> = runs.map(|(run, _)| *run).collect();
        let mut asked = Vec::new();
        for (run, path) in runs.iter().flat_map(|run| places.iter().map(move |path| (*run, path))) {
            let ask = |number| Answer::TakenBack { number, path: path.clone() };
            asked.push((run, Runners::put(&mut table, run, ask, Vec::new())));
        }
        drop(table);
        let until = Instant::now() + ENDS_WITHIN;
        let has_ended = |(run, number): (u64, Option<u64>)| {
            let said = number.and_then(|number| self.hear(number, until));
            said == Some(Ok(())) || !self.table().runs.contains_key(&run)
        };
        // Each is waited for, whatever one says.
        asked.into_iter().map(has_ended).filter(|ended| !ended).count() == 0
    }
}

/// Opens the folder at `place` through no link, so that whoever can write to a
/// folder on the way leads nobody elsewhere by one.
fn open(place: &str) -> Result<OwnedFd, Refused> {
    if place.len() > IN_PLACE_PATH_MAX {
        return Err(Refused::InPlace(NotInPlace::Failed));
    }
    Dir::open_through_none(place).map(OwnedFd::from).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Refused::InPlace(NotInPlace::Moved),
        // A link on the way is no folder to the kernel.
        _ if fs::canonicalize(place).is_ok_and(|real| real.to_str() != Some(place)) => {
            Refused::InPlace(NotInPlace::Link)
        }
        _ => Refused::Failed(why(&error)),
    })
}

#[cfg(test)]
pub(crate) mod tests;
