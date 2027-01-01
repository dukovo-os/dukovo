// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The setup of the guide to flows of steps, by a program that makes a
//! backup.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: setup_flow
struct Setup {
    path: Vec<u32>,
    name: String,
    made: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { path: vec![0], name: String::new(), made: false }
    }
}

#[derive(Commands)]
enum SetupCommand {
    /// Shows the pages of a path.
    Show(Vec<u32>),
    /// Sets the name of the backup.
    Name(String),
    /// Goes to the next step.
    Next,
    /// Makes the backup.
    Make,
    /// Leaves the setup and what was entered.
    #[command(confirm)]
    Discard,
}

impl Setup {
    #[allow(clippy::trivially_copy_pass_by_ref, reason = "a stack takes methods of this shape")]
    fn page(&self, step: &u32) -> Page<SetupCommand> {
        match step {
            0 => Page::new(
                t!("setup-where"),
                text_field(&self.name, SetupCommand::Name).accessible_name(t!("setup-name")),
            )
            .step_buttons(SetupCommand::Next),
            _ => Page::new(t!("setup-done"), text(t!("setup-ready")))
                .step_buttons(SetupCommand::Make),
        }
    }
}

impl Component for Setup {
    type Command = SetupCommand;

    fn view(&self) -> Element<SetupCommand> {
        pages(&self.path, SetupCommand::Show, Setup::page)
            .steps([t!("setup-where"), t!("setup-done")])
            .leave_asks((!self.name.is_empty()).then_some(SetupCommand::Discard))
            .into_element()
    }

    fn command_state(&self, command: &SetupCommand) -> CommandState {
        match command {
            SetupCommand::Next if self.name.is_empty() => {
                CommandState::unavailable(t!("setup-needs-name"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: SetupCommand, cx: &mut Cx<Self>) {
        match command {
            SetupCommand::Show(path) => self.path = path,
            SetupCommand::Name(name) => self.name = name,
            SetupCommand::Next => self.path.push(1),
            SetupCommand::Make => self.made = true,
            SetupCommand::Discard => cx.close_window(),
        }
    }
}
// ANCHOR_END: setup_flow

#[dukui::preview]
fn setup_flow_picture() -> App {
    shown(Setup::default, 480.0, 240.0)
}

#[test]
fn a_setup_goes_on_once_its_page_is_filled_in() {
    let mut app = TestApp::showing(Setup::default());
    app.expect(Role::Status, "Step 1 of 2: Where to");
    app.type_text("attic");
    app.press("Enter");
    app.expect(Role::Status, "Step 2 of 2: Ready");
}
