// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One Notes window of appendix A.1, and the app that opens it: the list of
//! notes with its search, selection, day sections and Delete, and the open
//! note beside it.
//!
//! The window holds what it shows (a `NoteList`, a selection and the open
//! note) and none of the notes, which `Library` keeps for every window. A
//! change to some notes reaches it as `NotesChanged` with the notes touched,
//! before any view is described again, so the list places only those.
//!
//! The search's text field and the editor's title and text fields wait for
//! `text_field` and `text_area` (PR 3b): `SetSearch` is what the search
//! field will send, and the tests send it by command.

use std::cell::Cell;

use dukui::prelude::*;
use dukui::{Changed, Subscriptions, changed_keys, subscriptions};

use crate::library::{Library, NoteCommand};
use crate::listing::NoteList;
use crate::order::{NoteOrder, NoteSection};
use crate::store::{Note, NoteId, NoteStore};

thread_local! {
    /// How many rows `note_row` has described on this thread.
    static DESCRIBED: Cell<usize> = const { Cell::new(0) };
}

/// How many rows the windows' lists have described on this thread since it
/// started: what a frame of a long list costs the app, which the budget
/// tests count.
pub fn described() -> usize {
    DESCRIBED.with(Cell::get)
}

/// What a person can do in one Notes window.
#[derive(Commands)]
#[commands(prefix = "notes-window", component = NotesWindow, uses(NoteCommand))]
pub enum NotesCommand {
    /// Makes a new note and opens it in this window.
    #[command(standard = New)]
    New,

    /// Opens a note in this window.
    #[command(view, arg = "note")]
    Open(NoteId),

    /// Lists only the notes whose title or text holds this text.
    #[command(view)]
    SetSearch(String),

    /// Lists the notes in this order.
    #[command(view)]
    SetOrder(NoteOrder),

    /// The note that New made, to open, or why it made none.
    #[command(internal)]
    Created(Result<NoteId, Text>),

    #[command(internal)]
    Select(SelectionChange<NoteId>),

    /// Notes were made, changed or deleted, so the list places them again.
    #[command(internal)]
    NotesChanged(Changed<NoteId>),
}

/// One Notes window: which notes it lists, which are selected, and which is
/// open.
pub struct NotesWindow {
    library: Shared<Library>,
    list: NoteList,
    selection: Selection<NoteId>,
    open: Option<NoteId>,
}

impl NotesWindow {
    /// A window on the app's notes, which lists every note.
    pub fn new() -> NotesWindow {
        NotesWindow::on(Shared::of_app())
    }

    /// A window on `library`.
    pub fn on(library: Shared<Library>) -> NotesWindow {
        let mut list = NoteList::new();
        list.place_all(&library.get());
        NotesWindow { library, list, selection: Selection::default(), open: None }
    }

    /// Places every note again on the CPU pool, for a new search or order.
    /// Only the newest search's rebuild runs to its end (section 13.6).
    fn place_all_later(&mut self, cx: &mut Cx<NotesWindow>) {
        let library = self.library.get();
        self.list.place_all_later(cx, &library).latest("search");
    }

    /// Places again the notes a command made, changed or deleted, and
    /// follows what became of the window's open and selected notes.
    fn notes_changed(&mut self, change: &Changed<NoteId>) {
        let library = self.library.get();
        if change.is_all() {
            self.list.place_all(&library);
        } else {
            self.list.place(&library, &change.keys());
        }
        self.open = self.open.filter(|id| library.notes.contains_key(id));
        if change.is_own() && change.is_undo() {
            self.selection.select_keys(change.keys().iter().copied());
        }
    }

    /// Opens a note, selects it, and scrolls the list to it.
    fn show(&mut self, note: NoteId, cx: &mut Cx<NotesWindow>) {
        self.open = Some(note);
        self.selection.select(note);
        cx.reveal("notes", note);
    }

    fn visible_notes(&self) -> Keys<NoteId> {
        self.list.keys()
    }

    fn note_sections(&self) -> &[(NoteSection, usize)] {
        self.list.sections()
    }

    fn note_name(&self, id: NoteId) -> Text {
        title_of(&self.library.get().notes[&id])
    }

    fn note_row(&self, id: NoteId) -> Element<NotesCommand> {
        DESCRIBED.with(|described| described.set(described.get() + 1));
        let library = self.library.get();
        let note = &library.notes[&id]; // the list follows the library (section 18.2)
        let title = text(title_of(note)).single_line();
        let heading = if note.pinned {
            row![icon("pin", t!("note-pinned")), title].into_element()
        } else {
            title.into_element()
        };
        let preview = note.preview();
        let description = if note.pinned {
            t!("note-row-description-pinned", preview = preview)
        } else {
            t!("note-row-description", preview = preview)
        };
        col![heading, text(Text::data(preview)).caption().max_lines(1)].description(description)
    }

    /// What the list shows with no rows: a busy sign while the notes load,
    /// then why it is empty.
    fn empty_list(&self, library: &Library) -> Element<NotesCommand> {
        if !library.loaded {
            progress::busy().into_element()
        } else if self.list.search().is_empty() {
            text(t!("note-none")).caption().into_element()
        } else {
            text(t!("note-no-match")).caption().into_element()
        }
    }
}

impl Component for NotesWindow {
    type Command = NotesCommand;

    fn view(&self) -> Element<NotesCommand> {
        let library = self.library.get();
        let open = self.open.and_then(|id| library.notes.get(&id));
        split![
            list(Self::visible_notes, |window: &NotesWindow, id: &NoteId| window.note_row(*id))
                .row_name(|window: &NotesWindow, id: &NoteId| window.note_name(*id))
                .selection(&self.selection, NotesCommand::Select)
                .on_activate(NotesCommand::Open)
                .sections(Self::note_sections, |_: &NotesWindow, section: &NoteSection| {
                    section_header(section)
                })
                .empty(self.empty_list(&library))
                .accessible_name(t!("note-list-name"))
                .id("notes")
                .offer(NoteCommand::Delete { notes: self.selection.keys().clone() })
                .min_width(220.0),
            open.map_or_else(
                || text(t!("note-pick-one")).caption().center().into_element(),
                editor,
            ),
        ]
        .into()
    }

    fn run(&mut self, command: NotesCommand, cx: &mut Cx<NotesWindow>) {
        match command {
            NotesCommand::New => {
                cx.send(&self.library, NoteCommand::New).then(NotesCommand::Created);
            }
            NotesCommand::Created(Ok(note)) => {
                if !self.list.search().is_empty() {
                    // The note is listed whatever the search was, so the
                    // search ends, and the note is placed at once in the
                    // order shown as well as in the one that lands.
                    self.list.set_search(String::new());
                    self.place_all_later(cx);
                    self.list.place(&self.library.get(), &Keys::from([note]));
                }
                self.show(note, cx);
            }
            NotesCommand::Created(Err(reason)) => cx.announce(reason),
            NotesCommand::Open(note) => self.show(note, cx),
            NotesCommand::SetSearch(search) => {
                self.list.set_search(search);
                self.place_all_later(cx);
            }
            NotesCommand::SetOrder(order) => {
                self.list.set_order(order);
                self.place_all_later(cx);
            }
            NotesCommand::Select(change) => {
                self.selection.apply(change);
                if let Some(&note) = self.selection.only() {
                    self.open = Some(note);
                }
            }
            NotesCommand::NotesChanged(change) => self.notes_changed(&change),
        }
    }

    fn command_state(&self, command: &NotesCommand) -> CommandState {
        let library = self.library.get();
        match command {
            NotesCommand::New => library.command_state(&NoteCommand::New),
            NotesCommand::Open(note) if !library.notes.contains_key(note) => {
                CommandState::gone(t!("note-missing"))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<NotesCommand> {
        subscriptions![changed_keys(&self.library, NotesCommand::NotesChanged)]
    }

    fn ready(&self) -> bool {
        self.library.get().loaded
    }
}

/// What a section's header says: the pinned notes, a day, or the rest.
fn section_header(section: &NoteSection) -> Element<NotesCommand> {
    match section {
        NoteSection::Pinned => text(t!("note-section-pinned")),
        NoteSection::Day(day) => text(Text::data(day)),
        NoteSection::Rest => text(t!("note-section-rest")),
    }
    .into_element()
}

/// The open note: whether it is pinned, and its words. The title and
/// text fields come with `text_field` (PR 3b).
fn editor(note: &Note) -> Element<NotesCommand> {
    col![
        text(title_of(note)).heading(),
        toggle(note.pinned, |pinned| NoteCommand::SetPinned { note: note.id, pinned }),
        text(Text::data(&note.text)),
    ]
    .spacing(Space::Related)
    .padding(Space::Margin)
}

/// A note's title as a person reads it.
fn title_of(note: &Note) -> Text {
    if note.title.is_empty() { t!("note-untitled") } else { Text::data(&note.title) }
}

/// The app as `main` launches it and the tests build it: the notes, shared
/// by every window, and the window that lists them. The notes come from
/// `store` when the app starts.
pub fn notes_app(store: NoteStore) -> App {
    App::new("org.dukovo.notes").model_with(move || Library::new(store)).window(NotesWindow::new)
}
