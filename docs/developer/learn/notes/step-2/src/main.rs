//! Notes: a list of notes, one of which can be selected.

#![forbid(unsafe_code)]

// ANCHOR: imports
use std::collections::BTreeMap;

use dukui::prelude::*;

/// The most characters of a note's first line shown as its title.
const MOST_TITLE: usize = 80;
// ANCHOR_END: imports

/// What a person can do with the notes.
#[derive(Commands)]
enum NotesCommand {
    // ANCHOR: select-command
    /// Selects a note.
    #[command(internal)]
    Select(SelectionChange<u32>),
    // ANCHOR_END: select-command
}

// ANCHOR: state
#[derive(Default)]
struct Notes {
    notes: BTreeMap<u32, String>,
    selection: Selection<u32>,
}
// ANCHOR_END: state

impl Notes {
    // ANCHOR: examples
    /// Some notes to show, until a person can write their own.
    fn examples() -> Notes {
        let words = [
            "Packing list\nPassport, charger, walking boots",
            "Ideas for Sunday\nThe market, then the river path",
            "Shopping\nMilk, eggs, coffee",
        ];
        Notes { notes: (1..).zip(words.map(String::from)).collect(), ..Notes::default() }
    }
    // ANCHOR_END: examples

    // ANCHOR: rows
    /// The notes, newest first.
    fn listed(&self) -> Keys<u32> {
        self.notes.keys().rev().copied().collect()
    }

    fn row(&self, note: u32) -> Element<NotesCommand> {
        text(title_of(&self.notes[&note])).single_line().padding(Space::Related)
    }
    // ANCHOR_END: rows
}

// ANCHOR: title
/// A note's title: its first line with anything on it.
fn title_of(words: &str) -> Text {
    match words.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => Text::data(&line.chars().take(MOST_TITLE).collect::<String>()),
        None => t!("notes-untitled"),
    }
}
// ANCHOR_END: title

impl Component for Notes {
    type Command = NotesCommand;

    // ANCHOR: list
    fn view(&self) -> Element<NotesCommand> {
        list(Notes::listed, |notes: &Notes, note: &u32| notes.row(*note))
            .row_name(|notes: &Notes, note: &u32| title_of(&notes.notes[note]))
            .selection(&self.selection, NotesCommand::Select)
            .empty(text(t!("notes-none")).caption())
            .accessible_name(t!("notes-list"))
            .into()
    }
    // ANCHOR_END: list

    // ANCHOR: run
    fn run(&mut self, command: NotesCommand, _cx: &mut Cx<Notes>) {
        match command {
            NotesCommand::Select(change) => self.selection.apply(change),
        }
    }
    // ANCHOR_END: run
}

// ANCHOR: app
fn notes() -> App {
    App::new("org.example.notes").window(Notes::examples)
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
        let mut notes = Notes::examples();
        notes.selection.select(3);
        Window::new(notes).size(640.0, 400.0)
    };
    App::new("org.example.notes").window(window)
}
// ANCHOR_END: preview
