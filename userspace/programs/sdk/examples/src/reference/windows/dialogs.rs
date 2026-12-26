// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Questions an app asks in its window, by the packing list of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

struct Packing {
    name: String,
    items: u32,
    asking: bool,
    /// The new name as it is typed, while the dialog shows.
    typed: Option<String>,
}

#[derive(Commands)]
enum PackingCommand {
    /// Adds a thing to pack.
    Add,
    /// Asks whether to empty the list.
    AskEmpty,
    /// Empties the list.
    #[command(destructive)]
    Empty,
    /// Closes the dialog and keeps the list as it is.
    #[command(internal)]
    Keep,
    /// Asks for a new name.
    AskRename,
    /// Types the name of the list.
    #[command(view)]
    Name(String),
    /// Gives the list the typed name.
    Rename,
}

impl Component for Packing {
    type Command = PackingCommand;

    fn view(&self) -> Element<PackingCommand> {
        col![
            text(&self.name).heading(),
            text(t!("packing-count", count = self.items)),
            row![
                button(PackingCommand::Add),
                button(PackingCommand::AskRename),
                button(PackingCommand::AskEmpty),
            ],
        ]
        .padding(Space::Margin)
        .dialog(self.question())
    }

    fn run(&mut self, command: PackingCommand, _cx: &mut Cx<Self>) {
        match command {
            PackingCommand::Add => self.items += 1,
            PackingCommand::AskEmpty => self.asking = true,
            PackingCommand::Empty => {
                self.items = 0;
                self.asking = false;
            }
            PackingCommand::Keep => {
                self.asking = false;
                self.typed = None;
            }
            PackingCommand::AskRename => self.typed = Some(self.name.clone()),
            PackingCommand::Name(name) => self.typed = Some(name),
            PackingCommand::Rename => {
                if let Some(name) = self.typed.take() {
                    self.name = name;
                }
            }
        }
    }
}

impl Packing {
    fn question(&self) -> Option<Dialog<PackingCommand>> {
        if self.asking { Some(empty_question()) } else { self.typed.as_deref().map(rename_dialog) }
    }
}

// ANCHOR: task_dialog
fn empty_question() -> Dialog<PackingCommand> {
    task_dialog(t!("packing-ask"))
        .content(t!("packing-ask-detail"))
        .button(PackingCommand::Empty)
        .on_cancel(PackingCommand::Keep)
}
// ANCHOR_END: task_dialog

// ANCHOR: Dialog
// ANCHOR: dialog
fn rename_dialog(name: &str) -> Dialog<PackingCommand> {
    dialog(form![text_field(name, PackingCommand::Name)])
        .button(PackingCommand::Rename)
        .primary()
        .on_cancel(PackingCommand::Keep)
}
// ANCHOR_END: dialog
// ANCHOR_END: Dialog

fn list() -> Packing {
    Packing { name: "Lisbon".to_owned(), items: 3, asking: false, typed: None }
}

#[dukui::preview]
fn task_dialog_picture() -> App {
    App::new("org.example.packing")
        .window(|| Window::new(Packing { asking: true, ..list() }).size(480.0, 180.0))
}

#[dukui::preview]
fn dialog_picture() -> App {
    App::new("org.example.packing").window(|| {
        Window::new(Packing { typed: Some("Lisbon in June".into()), ..list() }).size(480.0, 180.0)
    })
}

#[test]
fn the_list_is_emptied_only_at_the_persons_word() {
    let mut app = TestApp::showing(list());
    app.click(Role::Button, "Empty list…");
    app.click(Role::Button, "Cancel");
    app.expect(Role::Label, "3 things to pack");
    app.click(Role::Button, "Empty list…");
    app.click(Role::Button, "Empty list");
    app.expect(Role::Label, "Nothing to pack");
}

#[test]
fn the_list_takes_the_typed_name() {
    let mut app = TestApp::showing(list());
    app.click(Role::Button, "Rename…");
    app.click(Role::TextField, "Name of the list");
    app.press("Ctrl+A");
    app.type_text("Porto");
    app.click(Role::Button, "Rename");
    app.expect(Role::Heading, "Porto");
}
