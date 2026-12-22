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

use dukui::menu::{self, ContextMenu, Entry, MenuBar, check_item, item, radio_items};
use dukui::prelude::*;
use dukui::subscription::{changed_keys, changes};
use dukui::{SystemEvent, context_menu, menu_bar, submenu, system};

use crate::library::{Library, NoteCommand, title_of};
use crate::listing::NoteList;
use crate::order::NoteSection;
use crate::prefs::{NotesPrefs, NotesPrefsCommand, PrefsWindow};
use crate::store::{Note, NoteId, NoteStore};

#[cfg(all(test, feature = "testing"))]
thread_local! {
    /// How many rows `note_row` has described on this thread.
    static DESCRIBED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many rows the windows' lists have described on this thread since it
/// started: what a frame of a long list costs the app, which the budget
/// tests count.
#[cfg(all(test, feature = "testing"))]
pub fn described() -> usize {
    DESCRIBED.with(std::cell::Cell::get)
}

// ANCHOR: commands
/// What a person can do in one Notes window.
#[derive(Commands)]
#[commands(prefix = "notes-window", component = NotesWindow, uses(NoteCommand, NotesPrefsCommand))]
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

    /// The note that New made, to open, or why it made none.
    #[command(internal)]
    Created(Result<NoteId, Text>),

    #[command(internal)]
    Select(SelectionChange<NoteId>),

    /// Notes were made, changed or deleted, so the list places them again.
    #[command(internal)]
    NotesChanged(Changed<NoteId>),

    /// The preferences changed, perhaps the order.
    #[command(internal)]
    PrefsChanged,

    /// Something of the machine changed, perhaps the time zone, and with it
    /// the day a note falls on.
    #[command(internal)]
    System(SystemEvent),
}
// ANCHOR_END: commands

/// One Notes window: which notes it lists, which are selected, and which is
/// open.
pub struct NotesWindow {
    library: Shared<Library>,
    prefs: Shared<NotesPrefs>,
    list: NoteList,
    selection: Selection<NoteId>,
    open: Option<NoteId>,
}

impl NotesWindow {
    /// A window on the app's notes, which lists every note.
    pub fn new() -> NotesWindow {
        NotesWindow::on(Shared::of_app(), Shared::of_app())
    }

    /// A window on `library`, listed as `prefs` say.
    pub fn on(library: Shared<Library>, prefs: Shared<NotesPrefs>) -> NotesWindow {
        let mut list = NoteList::new();
        list.set_order(prefs.get().order);
        list.place_all(&library.get());
        NotesWindow { library, prefs, list, selection: Selection::default(), open: None }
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
            // What the undo changed is what the person goes on with, but
            // for the notes it took away.
            let mut shown = change.keys().to_vec();
            shown.retain(|id| library.notes.contains_key(id));
            drop(library);
            self.selection.select_keys(shown);
            self.open_selected();
        }
    }

    /// Opens the selected note when it is the only one.
    fn open_selected(&mut self) {
        if let Some(&note) = self.selection.only() {
            self.open = Some(note);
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
        #[cfg(all(test, feature = "testing"))]
        DESCRIBED.with(|described| described.set(described.get() + 1));
        let library = self.library.get();
        let note = &library.notes[&id]; // the list follows the library (section 18.2)
        let prefs = self.prefs.get();
        let title = text(title_of(note)).single_line();
        let heading = if note.pinned {
            row![icon("pin", t!("note-pinned")), title].into_element()
        } else {
            title.into_element()
        };
        col![
            heading,
            prefs
                .show_dates
                .then(|| text(format::date(note.changed.date(), DateStyle::Short)).caption()),
            (prefs.preview_lines > 0).then(|| {
                text(Text::data(note.preview())).caption().max_lines(prefs.preview_lines.into())
            }),
        ]
    }

    /// What the list shows with no rows: a busy sign while the notes load,
    /// then why it is empty, which the info bar says when they could not be
    /// read.
    fn empty_list(&self, library: &Library) -> Element<NotesCommand> {
        if !library.loaded {
            progress::busy().into_element()
        } else if library.load_error.is_some() {
            Element::empty()
        } else if self.list.search().is_empty() {
            text(t!("note-none")).caption().into_element()
        } else {
            text(t!("note-no-match")).caption().into_element()
        }
    }

    // ANCHOR: menus
    fn note_menu(&self) -> ContextMenu<NotesCommand> {
        let library = self.library.get();
        context_menu![
            self.selection.only().and_then(|id| library.notes.get(id)).map(pin_item),
            item(NoteCommand::Delete { notes: self.selection.keys().clone() }),
        ]
    }

    fn menus(&self, open: Option<&Note>) -> MenuBar<NotesCommand> {
        menu_bar![
            menu::file![],
            menu::edit![],
            menu![
                t!("menu-note"),
                open.map(pin_item),
                submenu![
                    t!("menu-sort-by"),
                    radio_items(self.prefs.get().order, NotesPrefsCommand::Order)
                ],
            ],
            menu::help![],
        ]
    }
    // ANCHOR_END: menus
}

fn pin_item(note: &Note) -> Entry<NotesCommand> {
    check_item(note.pinned, |pinned| NoteCommand::SetPinned { note: note.id, pinned })
}

// ANCHOR: window
impl Component for NotesWindow {
    type Command = NotesCommand;

    fn view(&self) -> Element<NotesCommand> {
        let library = self.library.get();
        let open = self.open.and_then(|id| library.notes.get(&id));
        let panes = split![
            col![
                search_field(self.list.search(), NotesCommand::SetSearch),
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
                    .context_menu(Self::note_menu),
            ]
            .min_width(220.0),
            col![
                library.load_error.as_ref().map(|error| {
                    info_bar(InfoKind::Error, t!("note-load-error", reason = error.reason()))
                }),
                (library.unread > 0).then(|| {
                    info_bar(InfoKind::Warning, t!("note-some-unread", count = library.unread))
                }),
                library.save_error.as_ref().map(|error| {
                    info_bar(InfoKind::Error, t!("note-save-error", reason = error.reason()))
                        .command(NoteCommand::SaveAgain)
                }),
                open.map_or_else(
                    || text(t!("note-pick-one")).caption().center().into_element(),
                    editor,
                ),
            ],
        ];
        col![self.menus(open), panes.height(Length::Fill)]
            .window_title(open.map(|note| t!("note-window-title", title = title_of(note))))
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
                cx.focus("title");
            }
            NotesCommand::Created(Err(reason)) => cx.announce(reason),
            NotesCommand::Open(note) => self.show(note, cx),
            NotesCommand::SetSearch(search) => {
                self.list.set_search(search);
                self.place_all_later(cx);
            }
            NotesCommand::Select(change) => {
                self.selection.apply(change);
                self.open_selected();
            }
            NotesCommand::NotesChanged(change) => self.notes_changed(&change),
            NotesCommand::System(SystemEvent::ClockChanged) => {
                self.list.place_all(&self.library.get());
            }
            NotesCommand::System(_) => {}
            NotesCommand::PrefsChanged => {
                let order = self.prefs.get().order;
                if order != self.list.order() {
                    self.list.set_order(order);
                    self.place_all_later(cx);
                }
            }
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
        subscriptions![
            changed_keys(&self.library, NotesCommand::NotesChanged),
            changes(&self.prefs, NotesCommand::PrefsChanged),
            system::events(NotesCommand::System),
        ]
    }

    fn ready(&self) -> bool {
        self.library.get().loaded
    }
}
// ANCHOR_END: window

/// What a section's header says: the pinned notes, a day, or the rest.
fn section_header(section: &NoteSection) -> Element<NotesCommand> {
    match section {
        NoteSection::Pinned => text(t!("note-section-pinned")),
        NoteSection::Day(day) => text(format::date(*day, DateStyle::Medium)),
        NoteSection::Rest => text(t!("note-section-rest")),
    }
    .into_element()
}

// ANCHOR: component
/// The open note: its title, whether it is pinned, and its text.
fn editor(note: &Note) -> Element<NotesCommand> {
    col![
        row![
            text_field(&note.title, |title| NoteCommand::SetTitle { note: note.id, title })
                .placeholder(t!("note-untitled"))
                .id("title")
                .width(Length::Fill),
            toggle(note.pinned, |pinned| NoteCommand::SetPinned { note: note.id, pinned }),
        ]
        .spacing(Space::Related),
        text_area(&note.text, |text| NoteCommand::SetText { note: note.id, text })
            .height(Length::Fill),
    ]
    .spacing(Space::Related)
    .padding(Space::Margin)
}
// ANCHOR_END: component

/// The app over `store`, as the tests build it.
#[cfg(all(test, feature = "testing"))]
pub fn notes_app(store: NoteStore) -> App {
    notes_app_with(move || store)
}

/// The app: the notes, shared by every window, the window that lists them
/// and the preferences. `store` is made when the app starts, inside the app,
/// where its data folder is known.
pub fn notes_app_with(store: impl FnOnce() -> NoteStore + 'static) -> App {
    App::new("org.dukovo.notes")
        .model_with(move || Library::new(store()))
        .stored::<NotesPrefs>()
        .window(NotesWindow::new)
        .preferences(PrefsWindow::new)
}
