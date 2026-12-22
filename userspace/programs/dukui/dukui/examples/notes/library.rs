// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notes every window shares (appendix A.1): `Library`, the commands
//! that change it, and the queries and the prompt it offers clients.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dukui::{
    Carried, CommandState, Commands, DateTime, Declare, Keys, Model, ModelCx, Names, Prompt,
    QueryValue, Reason, Text, prompts, queries, t,
};

use crate::store::{Found, Note, NoteId, NoteStore, StoreError};

// ANCHOR: model-commands
/// What a person, a script or a client can do with notes.
#[derive(Commands)]
#[commands(model = Library)]
pub enum NoteCommand {
    /// Makes a new, empty note and answers with its ID.
    #[command(returns = NoteId)]
    New,
    /// Deletes notes. Undo puts them back.
    #[command(standard = Delete)]
    Delete { notes: Keys<NoteId> },
    /// Pins a note to the top of the list, or unpins it.
    SetPinned {
        note: NoteId,
        #[value]
        pinned: bool,
    },
    /// Sets a note's title.
    SetTitle {
        note: NoteId,
        #[value]
        title: String,
    },
    /// Sets a note's whole text.
    SetText {
        note: NoteId,
        #[value]
        text: String,
    },
    /// Tries again to save the notes whose last save failed.
    #[command(long)]
    SaveAgain,
    /// Puts deleted notes back.
    #[command(internal)]
    Restore(Vec<Note>),
    /// The notes were read from disk.
    #[command(internal)]
    Loaded(Carried<Result<Found, StoreError>>),
    /// A note's file was brought up to date, or could not be.
    #[command(internal)]
    Written { note: NoteId, result: Carried<Result<(), StoreError>> },
}
// ANCHOR_END: model-commands

// ANCHOR: model
/// Every note, read from disk once and kept up to date there.
pub struct Library {
    store: NoteStore,
    pub notes: Arc<HashMap<NoteId, Note>>,
    pub loaded: bool,
    pub load_error: Option<StoreError>,
    /// How many notes' files could not be read.
    pub unread: usize,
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
            unread: 0,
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

    /// A note changed, was made or went: writes it, and says which one, so
    /// that the windows show it as it is now.
    fn changed(&self, note: NoteId, cx: &mut ModelCx<Library>) {
        self.write(note, cx);
        cx.touched(note);
    }
}

impl Model for Library {
    type Command = NoteCommand;

    fn declare(d: &mut Declare<Library>) {
        d.names::<NoteId>().queries().prompts().reports_touched();
    }

    fn start(&self, cx: &mut ModelCx<Library>) {
        let store = self.store.clone();
        cx.spawn(
            async move { store.load_all().await },
            |result: Carried<Result<Found, StoreError>>| NoteCommand::Loaded(result),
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
                    self.changed(note, cx);
                }
            }
            NoteCommand::Loaded(result) => {
                match result.into_inner() {
                    Ok(Found { notes, unread }) => {
                        self.notes =
                            Arc::new(notes.into_iter().map(|note| (note.id, note)).collect());
                        self.unread = unread;
                    }
                    Err(error) => self.load_error = Some(error),
                }
                self.loaded = true;
                cx.touched_all();
            }
            NoteCommand::Written { note, result } => match result.into_inner() {
                Ok(()) => {
                    self.unsaved.remove(&note);
                    if self.unsaved.is_empty() && self.save_error.take().is_some() {
                        // The windows stop saying that a save failed.
                        cx.touched(note);
                    }
                }
                Err(error) => {
                    self.unsaved.insert(note);
                    cx.fail(error.reason());
                    self.save_error = Some(error);
                    // The windows say so.
                    cx.touched(note);
                }
            },
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        let missing = |note: &NoteId| !self.notes.contains_key(note);
        match command {
            NoteCommand::New if !self.loaded => CommandState::unavailable(t!("note-still-loading")),
            NoteCommand::Delete { notes } if notes.is_empty() => {
                CommandState::unavailable(t!("note-nothing-selected"))
            }
            NoteCommand::Delete { notes } if notes.iter().any(missing) => {
                CommandState::gone(t!("note-missing"))
            }
            NoteCommand::SetPinned { note, .. }
            | NoteCommand::SetTitle { note, .. }
            | NoteCommand::SetText { note, .. }
                if missing(note) =>
            {
                CommandState::gone(t!("note-missing"))
            }
            NoteCommand::SaveAgain if self.unsaved.is_empty() => {
                CommandState::unavailable(t!("note-all-saved"))
            }
            _ => CommandState::available(),
        }
    }

    fn ready(&self) -> bool {
        self.loaded
    }
}
// ANCHOR_END: model

/// A note's ID reads as its title on cards, in the undo history and in the
/// actions log.
impl Names<NoteId> for Library {
    fn name(&self, note: &NoteId) -> Option<Text> {
        self.notes.get(note).map(title_of)
    }
}

// ANCHOR: queries
#[queries]
impl Library {
    /// Every note, in no particular order, without its text: its ID, its
    /// title, whether it is pinned, and when it last changed.
    fn notes(&self) -> Vec<NoteSummary> {
        self.notes.values().map(NoteSummary::of).collect()
    }

    /// The whole text of one note.
    #[query(sensitive)]
    fn text(&self, note: NoteId) -> Result<String, Text> {
        self.notes.get(&note).map(|found| found.text.clone()).ok_or_else(|| t!("note-missing"))
    }
}

/// What a person can pick in an AI client to work with their notes.
#[prompts]
impl Library {
    // The macro reads a prompt as a method of its model.
    #[allow(clippy::unused_self)]
    /// Asks for a short summary of one note and the tasks it holds.
    fn summarize_note(&self, note: NoteId) -> Prompt {
        Prompt::new().query(Library::TEXT, note)
    }
}
// ANCHOR_END: queries

/// A note as a client sees it in a list.
#[derive(QueryValue)]
pub struct NoteSummary {
    id: NoteId,
    title: String,
    pinned: bool,
    changed: DateTime,
}

impl NoteSummary {
    fn of(note: &Note) -> NoteSummary {
        NoteSummary {
            id: note.id,
            title: note.title.clone(),
            pinned: note.pinned,
            changed: note.changed,
        }
    }
}

/// A note's title as a person reads it.
pub fn title_of(note: &Note) -> Text {
    if note.title.trim().is_empty() { t!("note-untitled") } else { Text::data(&note.title) }
}
