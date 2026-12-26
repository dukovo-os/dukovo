//! Notes: a list of notes, which can be made and deleted.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

// ANCHOR: imports
use dukui::menu::{self, MenuBar};
use dukui::menu_bar;
use dukui::prelude::*;
// ANCHOR_END: imports

/// The most characters of a note's first line shown as its title.
const MOST_TITLE: usize = 80;

/// What a person can do with the notes.
#[derive(Commands)]
enum NotesCommand {
    // ANCHOR: commands
    /// Makes a new, empty note and selects it.
    #[command(standard = New)]
    New,
    /// Deletes the selected note.
    #[command(standard = Delete)]
    Delete,
    // ANCHOR_END: commands
    /// Selects a note.
    #[command(internal)]
    Select(SelectionChange<u32>),
}

// ANCHOR: state
#[derive(Default)]
struct Notes {
    notes: BTreeMap<u32, String>,
    /// The highest number any note has had, which no new one takes again.
    last: u32,
    selection: Selection<u32>,
}
// ANCHOR_END: state

impl Notes {
    // ANCHOR: menus
    fn menus() -> MenuBar<NotesCommand> {
        menu_bar![menu::file![], menu::edit![], menu::help![]]
    }
    // ANCHOR_END: menus

    /// The notes, newest first.
    fn listed(&self) -> Keys<u32> {
        self.notes.keys().rev().copied().collect()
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

    // ANCHOR: buttons
    fn view(&self) -> Element<NotesCommand> {
        let notes = col![
            row![button(NotesCommand::New), button(NotesCommand::Delete)],
            list(Notes::listed, |notes: &Notes, note: &u32| notes.row(*note))
                .row_name(|notes: &Notes, note: &u32| title_of(&notes.notes[note]))
                .selection(&self.selection, NotesCommand::Select)
                .empty(text(t!("notes-none")).caption())
                .accessible_name(t!("notes-list"))
                .height(Length::Fill),
        ]
        .padding(Space::Related);
        col![Notes::menus(), notes.height(Length::Fill)]
    }
    // ANCHOR_END: buttons

    // ANCHOR: run
    fn run(&mut self, command: NotesCommand, _cx: &mut Cx<Notes>) {
        match command {
            NotesCommand::New => {
                self.last = self.last.saturating_add(1);
                self.notes.insert(self.last, String::new());
                self.selection.select(self.last);
            }
            NotesCommand::Delete => {
                if let Some(&note) = self.selection.only() {
                    self.notes.remove(&note);
                    self.selection = Selection::default();
                }
            }
            NotesCommand::Select(change) => self.selection.apply(change),
        }
    }
    // ANCHOR_END: run
}

// ANCHOR: app
fn notes() -> App {
    App::new("org.example.notes").window(Notes::default)
}
// ANCHOR_END: app

fn main() -> dukui::Result {
    notes().launch()
}

// ANCHOR: preview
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
// ANCHOR_END: preview
