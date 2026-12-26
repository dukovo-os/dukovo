//! Notes: a list of notes and an editor for the one selected, which says why
//! a command cannot be used.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use dukui::menu::{self, MenuBar};
use dukui::menu_bar;
use dukui::prelude::*;

// ANCHOR: limit
/// The most notes kept: more than a person writes by hand, and few enough to
/// hold them all in memory.
const MOST_NOTES: usize = 1000;
// ANCHOR_END: limit

/// The most characters of a note's first line shown as its title.
const MOST_TITLE: usize = 80;

/// The most characters in a note: some thirty pages.
const MOST_CHARS: usize = 65_536;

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
}

#[derive(Default)]
struct Notes {
    notes: BTreeMap<u32, String>,
    /// The highest number any note has had, which no new one takes again:
    /// an undo may still bring back the note that had it.
    last: u32,
    selection: Selection<u32>,
}

impl Notes {
    fn menus() -> MenuBar<NotesCommand> {
        menu_bar![menu::file![], menu::edit![], menu::help![]]
    }

    /// The note that is open: the only one selected.
    fn open(&self) -> Option<(u32, &str)> {
        let &note = self.selection.only()?;
        Some((note, self.notes.get(&note)?))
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
            // ANCHOR: nothing-open
            None => text(t!("notes-pick-one")).caption().center(),
            // ANCHOR_END: nothing-open
        }
    }

    /// The notes, newest first.
    fn listed(&self) -> Keys<u32> {
        self.notes.keys().rev().copied().collect()
    }

    fn insert(&mut self, note: u32, text: String) {
        self.notes.insert(note, text);
        self.selection.select(note);
    }

    fn remove(&mut self, note: u32) -> Option<String> {
        let text = self.notes.remove(&note)?;
        if self.selection.only() == Some(&note) {
            self.selection = Selection::default();
        }
        Some(text)
    }

    fn row(&self, note: u32) -> Element<NotesCommand> {
        text(title_of(&self.notes[&note])).single_line().padding(Space::Related)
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
            col![self.editor()].padding(Space::Margin),
        ];
        col![Notes::menus(), panes.height(Length::Fill)]
    }

    fn run(&mut self, command: NotesCommand, cx: &mut Cx<Notes>) {
        match command {
            NotesCommand::New => {
                let note = self.last.saturating_add(1);
                self.last = note;
                self.insert(note, String::new());
                cx.focus("text");
                cx.undo(NotesCommand::Remove(note));
            }
            NotesCommand::Delete => {
                if let Some((note, _)) = self.open()
                    && let Some(text) = self.remove(note)
                {
                    cx.undo(NotesCommand::Restore { note, text });
                }
            }
            NotesCommand::Remove(note) => {
                if let Some(text) = self.remove(note) {
                    cx.undo(NotesCommand::Restore { note, text });
                }
            }
            NotesCommand::Restore { note, text } => {
                self.insert(note, text);
                cx.undo(NotesCommand::Remove(note));
            }
            NotesCommand::SetText { note, text } => {
                if let Some(words) = self.notes.get_mut(&note) {
                    let before = std::mem::replace(words, text);
                    cx.undo(NotesCommand::SetText { note, text: before });
                }
            }
            NotesCommand::Select(change) => self.selection.apply(change),
        }
    }

    // ANCHOR: state
    fn command_state(&self, command: &NotesCommand) -> CommandState {
        match command {
            NotesCommand::New if self.notes.len() >= MOST_NOTES => {
                CommandState::unavailable(t!("notes-full"))
            }
            NotesCommand::Delete if self.open().is_none() => {
                CommandState::unavailable(t!("notes-nothing-selected"))
            }
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: state
}

fn notes() -> App {
    App::new("org.example.notes").window(Notes::default)
}

fn main() -> dukui::Result {
    notes().launch()
}

/// The list with one note selected, for `dukovo preview`.
#[dukui::preview]
fn library() -> App {
    let window = || {
        let words = [
            "Packing list\nPassport, charger, walking boots",
            "Ideas for Sunday\nThe market, then the river path",
            "Shopping\nMilk, eggs, coffee",
        ];
        let notes = (1..).zip(words.map(String::from)).collect();
        let mut notes = Notes { notes, last: 3, ..Notes::default() };
        notes.selection.select(3);
        Window::new(notes).size(640.0, 400.0)
    };
    App::new("org.example.notes").window(window)
}
