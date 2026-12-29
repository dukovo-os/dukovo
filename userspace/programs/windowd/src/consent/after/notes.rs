// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that reads and changes the settings files for
//! [`After`](super::After). Another program may hold the lock of a settings
//! file for a second, and no frame waits for that.

use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use settings_file::lately::{Changed, Lately, Note, PAUSE, PutBack, Who, put_back};

use super::{Changes, now};
use crate::log;

/// A client, and since when what it did counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Since {
    /// By what its changes are noted.
    pub key: String,
    /// What it is called.
    pub name: String,
    /// In seconds since 1970.
    pub began: u64,
}

/// What the thread is asked for, each time by a press of the person's.
#[derive(Debug)]
pub enum Task {
    /// Look up what these clients changed.
    Stopped(Vec<Since>),
    /// Put it back.
    PutBack(Vec<Since>),
    /// Look up what this client changed in its last go.
    Last(Since),
    /// Put that back.
    PutLastBack(Since),
}

/// What it has for windowd.
#[derive(Debug)]
pub enum Found {
    /// What the clients that were stopped changed, and which those are: also
    /// clients that worked before windowd was started.
    Stopped(Vec<Changes>, Vec<Since>),
    /// What went back, or why nothing did.
    Back(Result<PutBack, String>),
    /// What the client of this name changed in its last go, or why that is
    /// not known.
    Last(String, Result<Vec<Changed>, String>),
    /// The client of this name changed nothing that could go back.
    NoLast(String),
}

/// The thread, as windowd has it. It ends with this.
#[derive(Debug)]
pub struct Notes {
    tasks: Sender<Task>,
    found: Receiver<Found>,
    /// A byte in it for each thing found.
    woken: PipeReader,
}

impl Notes {
    /// Starts the thread for the settings in `home`.
    ///
    /// # Errors
    ///
    /// When the pipe or the thread cannot be made.
    pub fn start(home: PathBuf) -> io::Result<Notes> {
        let (tasks, asked) = mpsc::channel();
        let (says, found) = mpsc::channel();
        let (woken, wake) = io::pipe()?;
        let run = move || run(&home, &asked, (&says, wake));
        std::thread::Builder::new().name("clients' changes".to_owned()).spawn(run)?;
        Ok(Notes { tasks, found, woken })
    }

    /// Has the thread do `task`. Returns whether it is there to do it.
    pub fn ask(&self, task: Task) -> bool {
        self.tasks.send(task).is_ok()
    }

    /// What it found since this was asked last, and whether it has ended,
    /// which it does by a fault alone.
    pub fn take(&mut self) -> (Vec<Found>, bool) {
        let mut all = Vec::new();
        loop {
            match self.found.try_recv() {
                Ok(found) => {
                    // Its byte was written before it.
                    let _ = self.woken.read(&mut [0]);
                    all.push(found);
                }
                Err(TryRecvError::Empty) => return (all, false),
                Err(TryRecvError::Disconnected) => return (all, true),
            }
        }
    }

    /// What to wait on until something is found.
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.woken.as_fd()
    }
}

/// Does what is asked for until windowd wants nothing more.
fn run(home: &Path, asked: &Receiver<Task>, (says, mut wake): (&Sender<Found>, PipeWriter)) {
    while let Ok(task) = asked.recv() {
        let found = match task {
            Task::Stopped(stopped) => {
                let lately = read(home).unwrap_or_else(|why| {
                    log::say(&format!("clients: what they changed is not known: {why}"));
                    Lately::default()
                });
                let stopped = at_work_by(&lately, stopped, now());
                Found::Stopped(changed(&lately, &stopped), stopped)
            }
            Task::PutBack(stopped) => Found::Back(all_back(home, &stopped)),
            Task::Last(client) => {
                let keys = |note: &Note| note.keys.clone();
                let last = |lately| last_of(&lately, &client).into_iter().flat_map(keys).collect();
                Found::Last(client.name.clone(), read(home).map(last))
            }
            Task::PutLastBack(client) => match last_back(home, &client) {
                Ok(None) => Found::NoLast(client.name),
                Ok(Some(back)) => Found::Back(Ok(back)),
                Err(why) => Found::Back(Err(why)),
            },
        };
        if wake.write_all(&[0]).is_err() || says.send(found).is_err() {
            return;
        }
    }
}

/// The notes of `home`.
fn read(home: &Path) -> Result<Lately, String> {
    Lately::read(home).map_err(|err| format!("{}: {err}", Lately::file(home).display()))
}

/// The clients whose work a Stop at `at` ends, by the notes as well: `known`,
/// which windowd saw at work, and those that changed something within
/// [`PAUSE`] before. windowd knows nothing of what was before its own start,
/// and the notes do. A client's work began with the first change of the go
/// that goes on, unless windowd saw it earlier.
fn at_work_by(lately: &Lately, known: Vec<Since>, at: u64) -> Vec<Since> {
    let mut all = known;
    for note in lately.notes().iter().filter(|note| at.abs_diff(note.at) <= PAUSE) {
        let Who::Client { key, name, .. } = &note.who else { continue };
        // A client of an older system has none, and then it may be another's.
        if key.is_empty() {
            continue;
        }
        let go = lately.go_of(note.number);
        let first = lately.notes().iter().find(|note| go.contains(&note.number));
        let began = first.map_or(note.at, |first| first.at);
        match all.iter_mut().find(|client| client.key == *key) {
            Some(client) => client.began = client.began.min(began),
            None => all.push(Since { key: key.clone(), name: name.clone(), began }),
        }
    }
    all
}

/// What each of `clients` changed that can go back; none that changed nothing.
fn changed(lately: &Lately, clients: &[Since]) -> Vec<Changes> {
    let of = |client: &Since| {
        let backs = lately.would_go_back(&lately.of_client(&client.key, client.began));
        Changes { name: client.name.clone(), backs }
    };
    clients.iter().map(of).filter(|changes| !changes.backs.is_empty()).collect()
}

/// The notes of the last go of `client`, the oldest first.
fn last_of<'a>(lately: &'a Lately, client: &Since) -> Vec<&'a Note> {
    let Some(last) = lately.of_client(&client.key, client.began).pop() else { return Vec::new() };
    let go = lately.go_of(last);
    lately.notes().iter().filter(|note| go.contains(&note.number)).collect()
}

/// Puts back what `client` changed in its last go: None if there is none.
fn last_back(home: &Path, client: &Since) -> Result<Option<PutBack>, String> {
    let lately = read(home)?;
    let numbers: Vec<u64> = last_of(&lately, client).iter().map(|note| note.number).collect();
    if numbers.is_empty() {
        return Ok(None);
    }
    put_back(home, &numbers, &Who::Person, now()).map(Some)
}

/// Puts back what `clients` changed.
fn all_back(home: &Path, clients: &[Since]) -> Result<PutBack, String> {
    let lately = read(home)?;
    let its = |client: &Since| lately.of_client(&client.key, client.began);
    let numbers: Vec<u64> = clients.iter().flat_map(its).collect();
    put_back(home, &numbers, &Who::Person, now())
}
