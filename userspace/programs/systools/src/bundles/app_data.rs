// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders of apps' data a run is given, as its runner has them.
//!
//! A person's app finds its data at `~/app-data/NAME`, where nothing of it
//! is: the folder is in a place no program of theirs enters (ADR 1099).
//! bundled gives it to the run open, on the run's own connection, which
//! authd made, and the runner attaches it there in the app's view. With it
//! come the folders of the other apps whose data the person lets the app
//! read (`files.app-data`), each at its own name.
//!
//! An app that runs without authd is root's or a system account's. Nothing
//! is between that account and its files, so its apps keep their data in
//! its home, at that same path, and the runner makes the folder and brings
//! it to the version that runs (ADR 0384).

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::SystemTime;

use super::folder::Dir;
use super::names;
use super::protocol::{self, Answer, FOLDERS_MAX, Found};
use super::run::{Given, folder_names, own_folder};
use super::snapshots::{self, Copying};
use crate::bundled::APP_DATA;

/// A folder of an app's data, for a view.
#[derive(Debug)]
pub(crate) struct Folder {
    /// Where the app finds it.
    pub(crate) path: String,
    /// The folder itself, when bundled gave it: nothing is at its path
    /// then. Without it, it is there.
    pub(crate) handed: Option<OwnedFd>,
}

/// The folders of apps' data that a run is given.
#[derive(Debug)]
pub(crate) struct Folders {
    /// The app's own, to change.
    pub(crate) own: Folder,
    /// Other apps', to read.
    pub(crate) others: Vec<Folder>,
}

/// What a run of `found`'s version `version` is asked of: the app, what it
/// is given, and the home it runs in.
#[derive(Clone, Copy)]
pub(crate) struct Wanted<'a> {
    pub(crate) found: &'a Found,
    pub(crate) version: &'a str,
    pub(crate) given: &'a Given,
    pub(crate) home: &'a str,
}

impl Wanted<'_> {
    /// The other apps it reads the data of.
    fn others(&self) -> Vec<String> {
        self.given.app_data.iter().filter(|app| **app != self.found.id).cloned().collect()
    }

    /// The folder it finds apps' data in.
    fn app_data(&self) -> String {
        format!("{}/{APP_DATA}", self.home)
    }
}

/// Asks bundled for the folders on `input`, the run's connection, which
/// authd made: once, before the app runs. What bundled says of the data,
/// the person is told.
///
/// # Errors
///
/// Why the app does not run: bundled gives it no folder or is gone, or
/// what the run may not go on without was taken away meanwhile.
pub(crate) fn ask(
    input: &mut BufReader<UnixStream>,
    wanted: Wanted<'_>,
) -> Result<Folders, String> {
    let gone = || "bundled, which keeps the apps' data, went away: run it again".to_string();
    let app_data = wanted.app_data();
    let line = protocol::data_line(&wanted.others());
    input.get_ref().write_all(line.as_bytes()).map_err(|_| gone())?;
    let mut answers = Answers { input, fds: VecDeque::new(), byte: None };
    let mut folders = VecDeque::new();
    loop {
        match Answer::read(&mut answers).ok().flatten().ok_or_else(gone)? {
            Answer::Note(note) => eprintln!("bundle: {note}"),
            Answer::Folder { name, .. } => {
                let handed =
                    answers.fds.pop_front().ok_or("bundled named a folder it did not give")?;
                folders
                    .push_back(Folder { path: format!("{app_data}/{name}"), handed: Some(handed) });
            }
            Answer::Ok(_) => break,
            Answer::Error(why) => return Err(why),
            Answer::Revoked(name) if wanted.given.names.contains(&name) => {
                return Err(format!("it was stopped, as you took {name} away from it"));
            }
            Answer::Withdrawn(why) => return Err(format!("it was stopped: {why}")),
            // What it does not hold, taken away.
            _ => {}
        }
    }
    let own = folders.pop_front().ok_or("bundled gave it no folder for its data")?;
    Ok(Folders { own, others: folders.into() })
}

/// Asks bundled on `input`, the connection of a run that lends an app's data
/// to a command, for the folder that the person allowed: its name, and the
/// folder, open for what they allowed.
///
/// # Errors
///
/// Why there is none.
pub(crate) fn lent(input: &mut BufReader<UnixStream>) -> Result<(String, OwnedFd), String> {
    let gone = || "bundled, which keeps the apps' data, went away: run it again".to_string();
    input.get_ref().write_all(protocol::data_line(&[]).as_bytes()).map_err(|_| gone())?;
    let mut answers = Answers { input, fds: VecDeque::new(), byte: None };
    let mut folder = None;
    loop {
        match Answer::read(&mut answers).ok().flatten().ok_or_else(gone)? {
            Answer::Folder { name, .. } => {
                let fd = answers.fds.pop_front().ok_or("bundled named a folder it did not give")?;
                folder = Some((name, fd));
            }
            Answer::Ok(_) => return folder.ok_or_else(|| "bundled gave no folder".into()),
            Answer::Error(why) => return Err(why),
            _ => {}
        }
    }
}

/// The answers on a run's connection, with the descriptors that come with
/// them. What follows the last is another's to read, so it is read a byte
/// at a time, past what was read before.
struct Answers<'a> {
    input: &'a mut BufReader<UnixStream>,
    /// The descriptors that came, whose folders were not named yet.
    fds: VecDeque<OwnedFd>,
    byte: Option<[u8; 1]>,
}

impl BufRead for Answers<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.byte.is_none() && self.input.buffer().is_empty() {
            let (mut byte, mut fds) = ([0], Vec::new());
            // Its own folder, and as many others as it may ask for.
            let keep = (FOLDERS_MAX + 1).saturating_sub(self.fds.len());
            let read = loop {
                match sysapi::net::receive_with_fds(self.input.get_ref(), &mut byte, &mut fds, keep)
                {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    read => break read?,
                }
            };
            self.fds.extend(fds);
            self.byte = (read > 0).then_some(byte);
        }
        Ok(match &self.byte {
            Some(byte) => byte,
            None => self.input.buffer(),
        })
    }

    fn consume(&mut self, count: usize) {
        if count > 0 && self.byte.take().is_none() {
            self.input.consume(count);
        }
    }
}

impl Read for Answers<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = self.fill_buf()?.read(bytes)?;
        self.consume(read);
        Ok(read)
    }
}

/// The folders in the home of the account `uid`, whose app runs without
/// authd: its own made ready there, and those of the others that are there.
/// An app given all of the home finds the others in it.
///
/// # Errors
///
/// Why it has no folder of its own.
pub(super) fn at_home(wanted: Wanted<'_>, uid: u32) -> Result<Folders, String> {
    let (found, app_data) = (wanted.found, wanted.app_data());
    own_folder(&app_data, uid)?;
    // By its full ID where a folder has it, from before names, else by the
    // name its new folders take (ADR 0930).
    let entry = names::entry_at(&app_data, &found.id, &found.name);
    let path = format!("{app_data}/{entry}");
    own_folder(&path, uid)?;
    // Another version than last ran: its data as that one left it is kept
    // first, or brought back (ADR 0384).
    let carried = Dir::open(&app_data).map_err(|e| format!("{app_data}: {e}")).and_then(|dir| {
        let copy = snapshots::copier(&dir, &entry, Copying::default());
        snapshots::carry(&dir, &entry, wanted.version, SystemTime::now(), &copy)
    });
    let carried = carried.map_err(|why| not_ready(&found.id, wanted.version, &why))?;
    carried.iter().for_each(|said| eprintln!("bundle: {said}"));
    let others = if wanted.given.home { Vec::new() } else { others_at_home(&wanted, &app_data) };
    Ok(Folders { own: Folder { path, handed: None }, others })
}

/// Why the app `id` does not start: its data is not brought to `version`,
/// the one that runs, for the reason `why`.
pub(crate) fn not_ready(id: &str, version: &str, why: &str) -> String {
    format!("{id} {version} does not start, as its data may be another version's: {why}")
}

/// The folders of the other apps `wanted` reads that are in `app_data`: each
/// by its full ID where a folder has it, from before names, else by the
/// name bundled gives it (ADR 0930). An app bundled names no folder of, or
/// with no data, is left out.
fn others_at_home(wanted: &Wanted<'_>, app_data: &str) -> Vec<Folder> {
    let others = wanted.others();
    if others.is_empty() {
        return Vec::new();
    }
    let named = folder_names(&others).unwrap_or_else(|why| {
        let id = &wanted.found.id;
        eprintln!("bundle: {id}: the data of other apps is left out: {why}");
        Vec::new()
    });
    named
        .iter()
        .map(|(id, name)| format!("{app_data}/{}", names::entry_at(app_data, id, name)))
        .filter(|path| std::fs::symlink_metadata(path).is_ok())
        .map(|path| Folder { path, handed: None })
        .collect()
}
