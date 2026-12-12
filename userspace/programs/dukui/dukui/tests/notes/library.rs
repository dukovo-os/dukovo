// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Library` and `NoteCommand` of appendix A.1, written by hand as
//! `#[derive(Commands)]` will write them.
//!
//! Where A.1 uses what DukUI does not have yet, the nearest thing stands in:
//! `Text::message` for `t!`, hand-written impls for the derive. The queries,
//! the prompt and `Names` come with the derive and are left out.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dukui::{
    Attributes, Carried, CommandState, Commands, Declare, Keys, Model, ModelCommands, ModelCx,
    Reason, Text,
};

use crate::store::{Note, NoteId, NoteStore, StoreError};

/// What a person, a script or a client can do with notes.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteCommand {
    /// Makes a new, empty note and answers with its ID.
    New,
    /// Deletes notes. Undo puts them back.
    Delete { notes: Keys<NoteId> },
    /// Pins a note to the top of the list, or unpins it.
    SetPinned { note: NoteId, pinned: bool },
    /// Sets a note's title.
    SetTitle { note: NoteId, title: String },
    /// Sets a note's whole text.
    SetText { note: NoteId, text: String },
    /// Tries again to save the notes whose last save failed.
    SaveAgain,
    /// Puts deleted notes back.
    Restore(Vec<Note>),
    /// The notes were read from disk.
    Loaded(Carried<Result<Vec<Note>, StoreError>>),
    /// A note's file was brought up to date, or could not be.
    Written { note: NoteId, result: Carried<Result<(), StoreError>> },
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::New => "note.new",
            NoteCommand::Delete { .. } => "note.delete",
            NoteCommand::SetPinned { .. } => "note.set-pinned",
            NoteCommand::SetTitle { .. } => "note.set-title",
            NoteCommand::SetText { .. } => "note.set-text",
            NoteCommand::SaveAgain => "note.save-again",
            NoteCommand::Restore(_) => "note.restore",
            NoteCommand::Loaded(_) => "note.loaded",
            NoteCommand::Written { .. } => "note.written",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NoteCommand::New => Attributes::new().returns::<NoteId>(),
            NoteCommand::SaveAgain => Attributes::new().long(),
            NoteCommand::Restore(_) | NoteCommand::Loaded(_) | NoteCommand::Written { .. } => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }
}

impl ModelCommands for NoteCommand {
    type Model = Library;
}

/// Every note, read from disk once and kept up to date there.
pub struct Library {
    store: NoteStore,
    pub notes: Arc<HashMap<NoteId, Note>>,
    pub loaded: bool,
    pub load_error: Option<StoreError>,
    /// Notes whose last write failed.
    pub unsaved: HashSet<NoteId>,
    /// Why the last write failed.
    pub save_error: Option<StoreError>,
}

impl Library {
    pub fn new(store: NoteStore) -> Library {
        Library {
            store,
            notes: Arc::new(HashMap::new()),
            loaded: false,
            load_error: None,
            unsaved: HashSet::new(),
            save_error: None,
        }
    }

    /// Brings one note's file up to date in the background: writes the note,
    /// or removes its file if the note is gone. Only the newest state of each
    /// note is written.
    fn write(&self, note: NoteId, cx: &mut ModelCx<Library>) {
        let store = self.store.clone();
        let found = self.notes.get(&note).cloned();
        cx.spawn(
            async move {
                match found {
                    Some(found) => store.save(found).await,
                    None => store.remove(note).await,
                }
            },
            move |result: Carried<Result<(), StoreError>>| NoteCommand::Written { note, result },
        )
        .latest(note);
    }

    /// A note changed, was made or went: writes it, and says which one.
    fn changed(&self, note: NoteId, cx: &mut ModelCx<Library>) {
        self.write(note, cx);
        cx.touched(note);
    }
}

impl Model for Library {
    type Command = NoteCommand;

    fn declare(d: &mut Declare<Library>) {
        d.reports_touched();
    }

    fn start(&self, cx: &mut ModelCx<Library>) {
        let store = self.store.clone();
        cx.spawn(
            async move { store.load_all().await },
            |result: Carried<Result<Vec<Note>, StoreError>>| NoteCommand::Loaded(result),
        );
    }

    fn run(&mut self, command: NoteCommand, cx: &mut ModelCx<Library>) {
        match command {
            NoteCommand::New => {
                let note = Note::new(cx.new_id(), cx.now());
                let id = note.id;
                Arc::make_mut(&mut self.notes).insert(id, note);
                self.changed(id, cx);
                cx.undo(NoteCommand::Delete { notes: [id].into() });
                cx.reply(id);
            }
            NoteCommand::Delete { notes } => {
                let all = Arc::make_mut(&mut self.notes);
                let gone: Vec<Note> = notes.iter().filter_map(|id| all.remove(id)).collect();
                for note in &gone {
                    self.changed(note.id, cx);
                }
                cx.undo(NoteCommand::Restore(gone));
            }
            NoteCommand::Restore(notes) => {
                let ids: Keys<NoteId> = notes.iter().map(|note| note.id).collect();
                for note in notes {
                    let id = note.id;
                    Arc::make_mut(&mut self.notes).insert(id, note);
                    self.changed(id, cx);
                }
                cx.undo(NoteCommand::Delete { notes: ids });
            }
            NoteCommand::SetPinned { note, pinned } => {
                if let Some(found) = Arc::make_mut(&mut self.notes).get_mut(&note) {
                    let before = std::mem::replace(&mut found.pinned, pinned);
                    cx.undo(NoteCommand::SetPinned { note, pinned: before });
                    self.changed(note, cx);
                }
            }
            NoteCommand::SetTitle { note, title } => {
                if let Some(found) = Arc::make_mut(&mut self.notes).get_mut(&note) {
                    let before = std::mem::replace(&mut found.title, title);
                    found.changed = cx.now();
                    cx.undo(NoteCommand::SetTitle { note, title: before });
                    self.changed(note, cx);
                }
            }
            NoteCommand::SetText { note, text } => {
                if let Some(found) = Arc::make_mut(&mut self.notes).get_mut(&note) {
                    let before = std::mem::replace(&mut found.text, text);
                    found.changed = cx.now();
                    cx.undo(NoteCommand::SetText { note, text: before });
                    self.changed(note, cx);
                }
            }
            NoteCommand::SaveAgain => {
                for note in std::mem::take(&mut self.unsaved) {
                    self.write(note, cx);
                }
            }
            NoteCommand::Loaded(result) => {
                match result.into_inner() {
                    Ok(notes) => {
                        self.notes =
                            Arc::new(notes.into_iter().map(|note| (note.id, note)).collect());
                    }
                    Err(error) => self.load_error = Some(error),
                }
                self.loaded = true;
                cx.touched_all();
            }
            NoteCommand::Written { note, result } => match result.into_inner() {
                Ok(()) => {
                    self.unsaved.remove(&note);
                    if self.unsaved.is_empty() {
                        self.save_error = None;
                    }
                }
                Err(error) => {
                    self.unsaved.insert(note);
                    cx.fail(error.reason());
                    self.save_error = Some(error);
                }
            },
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        let missing = |note: &NoteId| !self.notes.contains_key(note);
        match command {
            NoteCommand::New if !self.loaded => {
                CommandState::unavailable(Text::message("note-still-loading"))
            }
            NoteCommand::Delete { notes } if notes.is_empty() => {
                CommandState::unavailable(Text::message("note-nothing-selected"))
            }
            NoteCommand::Delete { notes } if notes.iter().any(missing) => {
                CommandState::gone(Text::message("note-missing"))
            }
            NoteCommand::SetPinned { note, .. }
            | NoteCommand::SetTitle { note, .. }
            | NoteCommand::SetText { note, .. }
                if missing(note) =>
            {
                CommandState::gone(Text::message("note-missing"))
            }
            NoteCommand::SaveAgain if self.unsaved.is_empty() => {
                CommandState::unavailable(Text::message("note-all-saved"))
            }
            _ => CommandState::available(),
        }
    }

    fn ready(&self) -> bool {
        self.loaded
    }
}
