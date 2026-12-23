// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notes' storage as appendix A.1 uses it: `Note`, `NoteId` and
//! `NoteStore`, which keeps one file per note in the app's data folder, or
//! holds the notes in memory so no test touches a person's files. A file
//! that cannot be read is left as it is and counted, and the window says
//! so; what a newer version of the app wrote in a file is kept there.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use dukui::{CommandArg, DateTime, FileError, FileErrorKind, FileRef, Reason};

/// A note's identifier, drawn at random by `cx.new_id()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, CommandArg)]
pub struct NoteId(pub u64);

/// How many characters of a note's text its row shows.
const PREVIEW_CHARACTERS: usize = 300;

/// One note.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Which note it is.
    pub id: NoteId,
    /// What the note is called, which may be empty.
    pub title: String,
    /// The whole text.
    pub text: String,
    /// Whether it stays at the top of the list.
    pub pinned: bool,
    /// When it last changed.
    pub changed: DateTime,
    /// What the note's file holds that this version of the app does not
    /// know, which goes back into the file with the note.
    pub more: toml::Table,
}

impl Note {
    /// A new, empty note made at `now`.
    pub fn new(id: NoteId, now: DateTime) -> Note {
        Note {
            id,
            title: String::new(),
            text: String::new(),
            pinned: false,
            changed: now,
            more: toml::Table::new(),
        }
    }

    /// The first 300 characters of the text, so a long note costs a row no
    /// more than a short one.
    pub fn preview(&self) -> &str {
        match self.text.char_indices().nth(PREVIEW_CHARACTERS) {
            Some((end, _)) => &self.text[..end],
            None => &self.text,
        }
    }
}

/// The notes a store holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub notes: Vec<Note>,
    /// How many files of notes could not be read.
    pub unread: usize,
}

/// Why a read or a write of the notes failed.
#[derive(Clone, Debug, PartialEq, Reason)]
pub enum StoreError {
    #[reason("note-error-disk-full")]
    DiskFull,
    #[reason("note-error-unreadable")]
    Unreadable,
    #[reason("note-error-unwritable")]
    Unwritable,
}

impl StoreError {
    fn of_write(error: &FileError) -> StoreError {
        match error.kind() {
            FileErrorKind::Full => StoreError::DiskFull,
            _ => StoreError::Unwritable,
        }
    }
}

/// What the in-memory store holds, shared by its clones.
#[derive(Default)]
pub struct Held {
    notes: Vec<Note>,
    failing: Option<StoreError>,
}

/// Where the notes are kept. Clones share one store.
#[derive(Clone)]
pub enum NoteStore {
    /// One file a note in this folder.
    Folder(Arc<PathBuf>),
    /// Notes held in memory, in no file.
    Memory(Arc<Mutex<Held>>),
}

impl NoteStore {
    /// A store of one file per note in `folder`.
    pub fn in_folder(folder: PathBuf) -> NoteStore {
        NoteStore::Folder(Arc::new(folder))
    }

    /// A store that holds `notes` in memory, which touches no file.
    pub fn in_memory(notes: Vec<Note>) -> NoteStore {
        NoteStore::Memory(Arc::new(Mutex::new(Held { notes, failing: None })))
    }

    /// Makes every later read and write of a store in memory fail with
    /// `error`, or work again with `None`.
    #[cfg(test)]
    pub fn fail_with(&self, error: Option<StoreError>) {
        if let NoteStore::Memory(held) = self {
            lock(held).failing = error;
        }
    }

    /// The notes a store in memory holds now, in the order saved.
    #[cfg(test)]
    pub fn saved(&self) -> Vec<Note> {
        match self {
            NoteStore::Memory(held) => lock(held).notes.clone(),
            NoteStore::Folder(_) => Vec::new(),
        }
    }

    /// Every note the store holds.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read.
    // ANCHOR: background-task
    pub async fn load_all(&self) -> Result<Found, StoreError> {
        match self {
            NoteStore::Memory(held) => {
                let held = lock(held);
                let found = Found { notes: held.notes.clone(), unread: 0 };
                held.failing.clone().map_or(Ok(found), Err)
            }
            NoteStore::Folder(folder) => {
                let folder = Arc::clone(folder);
                blocking(move || read_all(&folder).map_err(|_| StoreError::Unreadable)).await
            }
        }
    }

    /// Keeps `note` in place of the note with its ID, or as a new one.
    ///
    /// # Errors
    ///
    /// If the note cannot be written.
    pub async fn save(&self, note: Note) -> Result<(), StoreError> {
        match self {
            NoteStore::Memory(held) => {
                let mut held = lock(held);
                if let Some(error) = held.failing.clone() {
                    return Err(error);
                }
                match held.notes.iter_mut().rfind(|saved| saved.id == note.id) {
                    Some(saved) => *saved = note,
                    None => held.notes.push(note),
                }
                Ok(())
            }
            NoteStore::Folder(folder) => {
                let folder = Arc::clone(folder);
                blocking(move || {
                    write(&folder, &note).map_err(|error| StoreError::of_write(&error))
                })
                .await
            }
        }
    }
    // ANCHOR_END: background-task

    /// Forgets `note`. A note the store does not hold is no error.
    ///
    /// # Errors
    ///
    /// If its file cannot be removed.
    pub async fn remove(&self, note: NoteId) -> Result<(), StoreError> {
        match self {
            NoteStore::Memory(held) => {
                let mut held = lock(held);
                if let Some(error) = held.failing.clone() {
                    return Err(error);
                }
                held.notes.retain(|saved| saved.id != note);
                Ok(())
            }
            NoteStore::Folder(folder) => {
                let file = file_of(folder, note);
                blocking(move || match fs::remove_file(file) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        Err(StoreError::Unwritable)
                    }
                    _ => Ok(()),
                })
                .await
            }
        }
    }
}

fn lock(held: &Mutex<Held>) -> std::sync::MutexGuard<'_, Held> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs file work off the runtime's threads. A write that has started
/// finishes even when its task is dropped.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(done) => done,
        Err(panicked) => std::panic::resume_unwind(panicked.into_panic()),
    }
}

fn file_of(folder: &Path, note: NoteId) -> PathBuf {
    folder.join(format!("{}.note", note.0))
}

/// Writes the note's file. DukUI writes it whole beside the old one and
/// then puts it in its place, so a crash leaves the old note or the new one.
fn write(folder: &Path, note: &Note) -> Result<(), FileError> {
    let mut table = note.more.clone();
    table.insert("title".into(), note.title.clone().into());
    table.insert("text".into(), note.text.clone().into());
    table.insert("pinned".into(), note.pinned.into());
    table.insert("changed".into(), note.changed.to_string().into());
    FileRef::at(file_of(folder, note.id)).write_blocking(table.to_string().as_bytes())
}

/// Every `ID.note` file of `folder`. Other files, such as the preferences,
/// are not notes.
fn read_all(folder: &Path) -> io::Result<Found> {
    let mut found = Found::default();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "note") {
            continue;
        }
        match read(&path) {
            Some(note) => found.notes.push(note),
            None => found.unread += 1,
        }
    }
    found.notes.sort_by_key(|note| note.id);
    Ok(found)
}

/// The note in the file at `path`, if it can be read.
fn read(path: &Path) -> Option<Note> {
    let id = path.file_stem()?.to_str()?.parse().ok()?;
    parse(NoteId(id), &fs::read_to_string(path).ok()?)
}

fn parse(id: NoteId, text: &str) -> Option<Note> {
    let mut table: toml::Table = text.parse().ok()?;
    let mut take = |key| table.remove(key);
    Some(Note {
        id,
        title: take("title")?.as_str()?.to_owned(),
        text: take("text")?.as_str()?.to_owned(),
        pinned: take("pinned")?.as_bool()?,
        changed: take("changed")?.as_str()?.parse().ok()?,
        more: table,
    })
}

/// Groceries, Plans and Recipes as files in `folder`, for the tests of the
/// store that keeps them there.
#[cfg(test)]
pub fn write_samples(folder: &Path) {
    for note in crate::tests::sample_notes() {
        write(folder, &note).expect("the test's folder can be written");
    }
}
