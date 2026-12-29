// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Buttons, by the commands of a list of notes.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

#[derive(Default)]
struct Notes {
    notes: Vec<String>,
}

#[derive(Commands)]
enum NoteCommand {
    /// Adds an empty note.
    New,
    /// Deletes the last note.
    Delete,
}

impl Component for Notes {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        // ANCHOR: button
        row![button(NoteCommand::New).primary(), button(NoteCommand::Delete)]
            // ANCHOR_END: button
            .padding(Space::Margin)
    }

    fn run(&mut self, command: NoteCommand, _cx: &mut Cx<Self>) {
        match command {
            NoteCommand::New => self.notes.push(String::new()),
            NoteCommand::Delete => {
                self.notes.pop();
            }
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        match command {
            NoteCommand::Delete if self.notes.is_empty() => {
                CommandState::unavailable(t!("notes-none"))
            }
            _ => CommandState::available(),
        }
    }
}

#[dukui::preview]
fn button_picture() -> App {
    shown(Notes::default, 240.0, 80.0)
}

#[test]
fn a_new_note_can_be_deleted() {
    let mut app = TestApp::showing(Notes::default());
    assert!(!app.find(Role::Button, "Delete").is_enabled());
    app.click(Role::Button, "New note");
    assert!(app.find(Role::Button, "Delete").is_enabled());
}

#[test]
fn the_buttons_are_read_as_buttons() {
    let mut app = TestApp::new(button_picture());
    roles::hold(&mut app, &[("button", Role::Button, "New note")]);
}
