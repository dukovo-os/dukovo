// ANCHOR: component
//! Notes: a window that says it has no notes.

#![forbid(unsafe_code)]

use dukui::prelude::*;

#[derive(Default)]
struct Notes;

/// What a person can do with the notes: nothing yet.
#[derive(Commands)]
enum NotesCommand {}

impl Component for Notes {
    type Command = NotesCommand;

    fn view(&self) -> Element<NotesCommand> {
        col![spacer(), text(t!("notes-none")).caption(), spacer()].align(Align::Center)
    }

    fn run(&mut self, command: NotesCommand, _cx: &mut Cx<Notes>) {
        match command {}
    }
}
// ANCHOR_END: component

// ANCHOR: app
fn notes() -> App {
    App::new("org.example.notes").window(Notes::default)
}

fn main() -> dukui::Result {
    notes().launch()
}
// ANCHOR_END: app

// ANCHOR: preview
/// The app as it starts, for `dukovo preview`.
#[dukui::preview]
fn library() -> App {
    let window = || Window::new(Notes).size(640.0, 400.0);
    App::new("org.example.notes").window(window)
}
// ANCHOR_END: preview
