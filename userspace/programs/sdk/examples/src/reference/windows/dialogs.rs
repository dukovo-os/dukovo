// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Questions an app asks in its window, by the packing list of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{dialog, task_dialog};

#[derive(Default)]
struct Packing {
    items: u32,
    asking: bool,
    renaming: Option<String>,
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
    /// Keeps the list as it is.
    Keep,
    /// Types the name of the list.
    #[command(view)]
    Name(String),
    /// Names the list.
    Rename,
}

impl Component for Packing {
    type Command = PackingCommand;

    fn view(&self) -> Element<PackingCommand> {
        col![
            text(t!("packing-count", count = self.items)),
            row![button(PackingCommand::Add), button(PackingCommand::AskEmpty)],
            button(PackingCommand::Rename),
        ]
        .spacing(Space::Related)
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
                self.renaming = None;
            }
            PackingCommand::Name(name) => self.renaming = Some(name),
            PackingCommand::Rename => {
                self.renaming = match self.renaming {
                    Some(_) => None,
                    None => Some(String::new()),
                }
            }
        }
    }
}

impl Packing {
    fn question(&self) -> Option<Dialog<PackingCommand>> {
        if self.asking {
            Some(empty_question())
        } else {
            self.renaming.as_deref().map(rename_dialog)
        }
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
    dialog(text_field(name, PackingCommand::Name))
        .button(PackingCommand::Rename)
        .primary()
        .on_cancel(PackingCommand::Keep)
}
// ANCHOR_END: dialog
// ANCHOR_END: Dialog

fn asking() -> Packing {
    Packing { items: 3, asking: true, renaming: None }
}

#[dukui::preview]
fn task_dialog_picture() -> App {
    App::new("org.example.packing").window(|| Window::new(asking()).size(480.0, 320.0))
}

#[dukui::preview]
fn dialog_picture() -> App {
    App::new("org.example.packing").window(|| {
        let packing = Packing { items: 3, asking: false, renaming: Some("Lisbon".into()) };
        Window::new(packing).size(480.0, 320.0)
    })
}

#[test]
fn the_list_is_emptied_only_at_the_persons_word() {
    let mut app = TestApp::showing(asking());
    app.click(Role::Button, "Cancel");
    app.expect(Role::Label, "3 things to pack");
    app.click(Role::Button, "Empty list…");
    app.click(Role::Button, "Empty list");
    app.expect(Role::Label, "Nothing to pack");
}
