//! Notes: a list of notes and an editor for the one selected.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use dukui::menu::{self, MenuBar};
use dukui::menu_bar;
use dukui::prelude::*;

/// The most characters of a note's first line shown as its title.
const MOST_TITLE: usize = 80;

// ANCHOR: limit
/// The most characters in a note: some thirty pages.
const MOST_CHARS: usize = 65_536;
// ANCHOR_END: limit

/// What a person can do with the notes.
#[derive(Commands)]
enum NotesCommand {
    /// Makes a new, empty note and opens it.
    #[command(standard = New)]
    New,
    /// Deletes the selected note.
    #[command(standard = Delete)]
    Delete,
    // ANCHOR: set-text
    /// Sets a note's text.
    SetText {
        note: u32,
        #[value]
        text: String,
    },
    // ANCHOR_END: set-text
    /// Selects a note.
    #[command(internal)]
    Select(SelectionChange<u32>),
}

#[derive(Default)]
struct Notes {
    notes: BTreeMap<u32, String>,
    /// The highest number any note has had, which no new one takes again.
    last: u32,
    selection: Selection<u32>,
}

impl Notes {
    fn menus() -> MenuBar<NotesCommand> {
        menu_bar![menu::file![], menu::edit![], menu::help![]]
    }

    // ANCHOR: editor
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
            None => Element::empty(),
        }
    }
    // ANCHOR_END: editor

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

    // ANCHOR: split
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
    // ANCHOR_END: split

    fn run(&mut self, command: NotesCommand, cx: &mut Cx<Notes>) {
        match command {
            NotesCommand::New => {
                self.last = self.last.saturating_add(1);
                self.notes.insert(self.last, String::new());
                self.selection.select(self.last);
                // ANCHOR: focus
                cx.focus("text");
                // ANCHOR_END: focus
            }
            NotesCommand::Delete => {
                if let Some(&note) = self.selection.only() {
                    self.notes.remove(&note);
                    self.selection = Selection::default();
                }
            }
            // ANCHOR: set-text-run
            NotesCommand::SetText { note, text } => {
                if let Some(words) = self.notes.get_mut(&note) {
                    *words = text;
                }
            }
            // ANCHOR_END: set-text-run
            NotesCommand::Select(change) => self.selection.apply(change),
        }
    }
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
