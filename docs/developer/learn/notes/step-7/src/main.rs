//! Notes: a list of notes and an editor for the one selected, kept as files
//! in the app's own folder (`store.rs`).

#![forbid(unsafe_code)]

// ANCHOR: imports
mod store;

use std::collections::BTreeMap;

use dukui::menu::{self, MenuBar};
use dukui::prelude::*;
use dukui::{app, menu_bar};

use store::{Loaded, MOST_CHARS, MOST_NOTES};
// ANCHOR_END: imports

/// The most characters of a note's first line shown as its title.
const MOST_TITLE: usize = 80;

/// What a person can do with the notes.
#[derive(Commands)]
enum NotesCommand {
    /// Makes a new, empty note and opens it.
    #[command(standard = New)]
    New,
    /// Deletes the selected note. Undo puts it back.
    #[command(standard = Delete)]
    Delete,
    /// Sets a note's text.
    SetText {
        note: u32,
        #[value]
        text: String,
    },
    /// Selects a note.
    #[command(internal)]
    Select(SelectionChange<u32>),
    /// Takes a note away, as undoing New does.
    #[command(internal)]
    Remove(u32),
    /// Puts a deleted note back.
    #[command(internal)]
    Restore { note: u32, text: String },
    // ANCHOR: commands
    /// The notes were read from the disk.
    #[command(internal)]
    Loaded(Carried<Result<Loaded, String>>),
    /// A note's file was brought up to date, or could not be.
    #[command(internal)]
    Saved(Carried<Result<(), String>>),
    // ANCHOR_END: commands
}

// ANCHOR: state
#[derive(Default)]
struct Notes {
    notes: BTreeMap<u32, String>,
    /// The highest number any note has had, which no new one takes again:
    /// an undo may still bring back the note that had it.
    last: u32,
    selection: Selection<u32>,
    /// Whether the folder has been read, before which nothing is changed.
    loaded: bool,
    unread: usize,
    /// Why the last read or write failed.
    error: Option<String>,
}
// ANCHOR_END: state

impl Notes {
    fn menus() -> MenuBar<NotesCommand> {
        menu_bar![menu::file![], menu::edit![], menu::help![]]
    }

    /// The note that is open: the only one selected.
    fn open(&self) -> Option<(u32, &str)> {
        let &note = self.selection.only()?;
        Some((note, self.notes.get(&note)?))
    }

    /// The notes, newest first.
    fn listed(&self) -> Keys<u32> {
        self.notes.keys().rev().copied().collect()
    }

    // ANCHOR: save
    /// Brings one note's file up to date: its text, or its removal when the
    /// note is gone. Only the newest state of a note is written.
    fn save(&self, note: u32, cx: &mut Cx<Notes>) {
        let folder = app::data_folder();
        let text = self.notes.get(&note).cloned();
        cx.spawn_blocking(
            move || {
                let done = match text {
                    Some(text) => store::save(&folder, note, &text),
                    None => store::remove(&folder, note),
                };
                Carried::new(done.map_err(|error| error.to_string()))
            },
            NotesCommand::Saved,
        )
        .latest(note);
    }
    // ANCHOR_END: save

    // ANCHOR: helpers
    fn insert(&mut self, note: u32, text: String, cx: &mut Cx<Notes>) {
        self.notes.insert(note, text);
        self.selection.select(note);
        self.save(note, cx);
    }

    fn remove(&mut self, note: u32, cx: &mut Cx<Notes>) -> Option<String> {
        let text = self.notes.remove(&note)?;
        if self.selection.only() == Some(&note) {
            self.selection = Selection::default();
        }
        self.save(note, cx);
        Some(text)
    }
    // ANCHOR_END: helpers

    fn row(&self, note: u32) -> Element<NotesCommand> {
        text(title_of(&self.notes[&note])).single_line().padding(Space::Related)
    }

    fn editor(&self) -> Element<NotesCommand> {
        match self.open() {
            Some((note, words)) => {
                text_area(words, move |text| NotesCommand::SetText { note, text })
                    .max_length(MOST_CHARS)
                    .id("text")
                    .width(Length::Fill)
                    .height(Length::Fill)
            }
            None => text(t!("notes-pick-one")).caption().center(),
        }
    }
}

/// A note's title: its first line with anything on it.
fn title_of(words: &str) -> Text {
    match words.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => Text::data(&line.chars().take(MOST_TITLE).collect::<String>()),
        None => t!("notes-untitled"),
    }
}

impl Component for Notes {
    type Command = NotesCommand;

    fn view(&self) -> Element<NotesCommand> {
        // ANCHOR: problems
        let problems = col![
            self.error.as_ref().map(|reason| {
                info_bar(InfoKind::Error, t!("notes-disk-error", reason = Text::data(reason)))
            }),
            (self.unread > 0)
                .then(|| { info_bar(InfoKind::Warning, t!("notes-unread", count = self.unread)) }),
        ];
        // ANCHOR_END: problems
        let panes = split![
            col![
                row![button(NotesCommand::New), button(NotesCommand::Delete)],
                list(Notes::listed, |notes: &Notes, note: &u32| notes.row(*note))
                    .row_name(|notes: &Notes, note: &u32| title_of(&notes.notes[note]))
                    .selection(&self.selection, NotesCommand::Select)
                    .empty(text(t!("notes-none")).caption())
                    .accessible_name(t!("notes-list"))
                    .height(Length::Fill),
            ]
            .padding(Space::Related)
            .min_width(220.0),
            col![problems, self.editor()].padding(Space::Margin),
        ];
        col![Notes::menus(), panes.height(Length::Fill)]
    }

    fn run(&mut self, command: NotesCommand, cx: &mut Cx<Notes>) {
        match command {
            NotesCommand::New => {
                let note = self.last.saturating_add(1);
                self.last = note;
                self.insert(note, String::new(), cx);
                cx.focus("text");
                cx.undo(NotesCommand::Remove(note));
            }
            NotesCommand::Delete => {
                if let Some((note, _)) = self.open()
                    && let Some(text) = self.remove(note, cx)
                {
                    cx.undo(NotesCommand::Restore { note, text });
                }
            }
            NotesCommand::Remove(note) => {
                if let Some(text) = self.remove(note, cx) {
                    cx.undo(NotesCommand::Restore { note, text });
                }
            }
            NotesCommand::Restore { note, text } => {
                self.insert(note, text, cx);
                cx.undo(NotesCommand::Remove(note));
            }
            NotesCommand::SetText { note, text } => {
                if let Some(words) = self.notes.get_mut(&note) {
                    let before = std::mem::replace(words, text);
                    cx.undo(NotesCommand::SetText { note, text: before });
                    self.save(note, cx);
                }
            }
            NotesCommand::Select(change) => self.selection.apply(change),
            // ANCHOR: loaded
            NotesCommand::Loaded(found) => match found.into_inner() {
                Ok(Loaded { notes, last, unread }) => {
                    self.notes = notes;
                    self.last = last;
                    self.unread = unread;
                    self.loaded = true;
                }
                Err(reason) => self.error = Some(reason),
            },
            NotesCommand::Saved(done) => self.error = done.into_inner().err(),
            // ANCHOR_END: loaded
        }
    }

    fn command_state(&self, command: &NotesCommand) -> CommandState {
        match command {
            // ANCHOR: loading
            NotesCommand::New if !self.loaded => CommandState::unavailable(t!("notes-loading")),
            // ANCHOR_END: loading
            NotesCommand::New if self.notes.len() >= MOST_NOTES => {
                CommandState::unavailable(t!("notes-full"))
            }
            NotesCommand::Delete if self.open().is_none() => {
                CommandState::unavailable(t!("notes-nothing-selected"))
            }
            _ => CommandState::available(),
        }
    }

    // ANCHOR: start
    fn start(&self, cx: &mut Cx<Notes>) {
        let folder = app::data_folder();
        cx.spawn_blocking(
            move || Carried::new(store::load(&folder).map_err(|error| error.to_string())),
            NotesCommand::Loaded,
        );
    }
    // ANCHOR_END: start
}

// ANCHOR: app
fn notes() -> App {
    App::new("org.example.notes").window(Notes::default).single_window()
}
// ANCHOR_END: app

fn main() -> dukui::Result {
    notes().launch()
}

// ANCHOR: preview
/// The app over a few notes, one of them open, for `dukovo preview`.
#[dukui::preview]
fn library() -> App {
    let window = || {
        let words = [
            "Packing list\nPassport, charger, walking boots",
            "Ideas for Sunday\nThe market, then the river path",
            "Shopping\nMilk, eggs, coffee",
        ];
        let folder = app::data_folder();
        for (note, text) in (1..).zip(words) {
            store::save(&folder, note, text).expect("the preview's folder takes a note");
        }
        let mut notes = Notes::default();
        notes.selection.select(3);
        Window::new(notes).size(640.0, 400.0)
    };
    App::new("org.example.notes").window(window).single_window()
}
// ANCHOR_END: preview
