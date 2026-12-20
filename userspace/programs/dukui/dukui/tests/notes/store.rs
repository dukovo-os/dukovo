// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notes' storage as appendix A.1 uses it: `Note`, `NoteId` and
//! `NoteStore`, with notes held in memory so no test touches a person's
//! files.

use std::sync::{Arc, Mutex, PoisonError};

use dukui::{CommandArg, DateTime, Reason};

/// A note's identifier, drawn at random by `cx.new_id()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, CommandArg)]
pub struct NoteId(pub u64);

/// How many characters of a note's text its row shows.
const PREVIEW_CHARACTERS: usize = 300;

/// One note.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: NoteId,
    pub title: String,
    pub text: String,
    pub pinned: bool,
    pub changed: DateTime,
}

impl Note {
    /// A new, empty note made at `now`.
    pub fn new(id: NoteId, now: DateTime) -> Note {
        Note { id, title: String::new(), text: String::new(), pinned: false, changed: now }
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

/// Why a read or a write of the notes failed.
#[derive(Clone, Debug, PartialEq, Reason)]
pub enum StoreError {
    #[reason("note-error-disk-full")]
    DiskFull,
    #[reason("note-error-unreadable")]
    Unreadable,
}

/// What the in-memory store holds, shared by its clones.
#[derive(Default)]
struct Held {
    notes: Vec<Note>,
    failing: Option<StoreError>,
}

/// Where the notes are kept. Clones share one store, as clones of the
/// folder-backed store share one folder.
#[derive(Clone)]
pub struct NoteStore(Arc<Mutex<Held>>);

impl NoteStore {
    /// A store that holds `notes` in memory.
    pub fn in_memory(notes: Vec<Note>) -> NoteStore {
        NoteStore(Arc::new(Mutex::new(Held { notes, failing: None })))
    }

    /// Makes every later read and write fail with `error`, or work again
    /// with `None`.
    pub fn fail_with(&self, error: Option<StoreError>) {
        self.held().failing = error;
    }

    /// The notes the store holds now, in the order saved.
    pub fn saved(&self) -> Vec<Note> {
        self.held().notes.clone()
    }

    pub async fn load_all(&self) -> Result<Vec<Note>, StoreError> {
        let held = self.held();
        held.failing.clone().map_or_else(|| Ok(held.notes.clone()), Err)
    }

    pub async fn save(&self, note: Note) -> Result<(), StoreError> {
        let mut held = self.held();
        if let Some(error) = held.failing.clone() {
            return Err(error);
        }
        match held.notes.iter_mut().find(|saved| saved.id == note.id) {
            Some(saved) => *saved = note,
            None => held.notes.push(note),
        }
        Ok(())
    }

    pub async fn remove(&self, note: NoteId) -> Result<(), StoreError> {
        let mut held = self.held();
        if let Some(error) = held.failing.clone() {
            return Err(error);
        }
        held.notes.retain(|saved| saved.id != note);
        Ok(())
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
