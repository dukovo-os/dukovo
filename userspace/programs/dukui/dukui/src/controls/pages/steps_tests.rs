// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A flow of steps in a window: its buttons and keys, what the screen
//! reader hears, and leaving it.

use super::{Page, pages};
use crate::access::Role;
use crate::command::CommandState;
use crate::element::{Element, IntoElement};
use crate::testing::{TestApp, Variants};
use crate::{Commands, Component, Cx, Text, col, text, text_field};

#[derive(Commands)]
enum FlowCommand {
    /// Shows the pages of a path.
    GoTo(Vec<u32>),
    /// Sets the name.
    Name(String),
    /// Goes to the next step.
    Next,
    /// Makes what the flow is for.
    Create,
    /// Leaves the flow and what was entered.
    #[command(confirm)]
    Discard,
}

struct Flow {
    path: Vec<u32>,
    name: String,
    done: &'static str,
}

impl Flow {
    #[allow(clippy::trivially_copy_pass_by_ref, reason = "a stack takes methods of this shape")]
    fn page(&self, step: &u32) -> Page<FlowCommand> {
        match step {
            0 => Page::new(
                Text::verbatim("Where"),
                col![
                    text_field(&self.name, FlowCommand::Name)
                        .accessible_name(Text::verbatim("Name"))
                ],
            )
            .step_buttons(FlowCommand::Next),
            1 => Page::new(Text::verbatim("What"), text(Text::verbatim("Choose what")))
                .step_buttons(FlowCommand::Next),
            _ => Page::new(Text::verbatim("Done"), text(Text::verbatim("All set")))
                .step_buttons(FlowCommand::Create),
        }
    }
}

impl Component for Flow {
    type Command = FlowCommand;

    fn view(&self) -> Element<FlowCommand> {
        if !self.done.is_empty() {
            return text(Text::verbatim(self.done)).into_element();
        }
        pages(&self.path, FlowCommand::GoTo, Flow::page)
            .steps(["Where", "What", "Done"].map(Text::verbatim))
            .leave_asks((!self.name.is_empty()).then_some(FlowCommand::Discard))
            .into_element()
    }

    fn command_state(&self, command: &FlowCommand) -> CommandState {
        match command {
            FlowCommand::Next if self.name.is_empty() => {
                CommandState::unavailable(Text::verbatim("Give it a name."))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: FlowCommand, _: &mut Cx<Flow>) {
        match command {
            FlowCommand::GoTo(path) => self.path = path,
            FlowCommand::Name(name) => self.name = name,
            FlowCommand::Next => self.path.push(self.path.len() as u32),
            FlowCommand::Create => self.done = "created",
            FlowCommand::Discard => self.done = "discarded",
        }
    }
}

fn flow() -> TestApp {
    let mut app = TestApp::showing(Flow { path: vec![0], name: String::new(), done: "" });
    app.settle();
    app
}

fn at_step(app: &mut TestApp, place: &str) {
    app.expect(Role::Status, place);
}

#[test]
fn the_main_button_is_dim_until_its_page_is_complete_and_enter_presses_it() {
    let mut app = flow();
    app.expect_none(Role::Button, "Back");
    app.press("Enter");
    at_step(&mut app, "Step 1 of 3: Where");
    app.type_text("lake");
    app.press("Enter");
    at_step(&mut app, "Step 2 of 3: What");
}

#[test]
fn back_goes_a_step_back_and_keeps_what_was_typed() {
    let mut app = flow();
    app.type_text("lake");
    app.click(Role::Button, "Next");
    app.click(Role::Button, "Back");
    app.settle();
    at_step(&mut app, "Step 1 of 3: Where");
    assert_eq!(app.find(Role::TextField, "Name").value(), "lake");
}

#[test]
fn the_reader_hears_the_step_and_its_title_at_each_move() {
    let mut app = flow();
    app.type_text("lake");
    app.press("Enter");
    app.settle();
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert!(said.contains(&"Step 2 of 3: What".to_owned()), "{said:?}");
}

#[test]
fn a_row_too_narrow_for_the_steps_says_which_step_it_is() {
    let mut app = flow();
    app.resize(200, 400);
    app.settle();
    app.expect(Role::Status, "Step 1 of 3: Where");
}

#[test]
fn closing_asks_only_when_something_would_be_lost() {
    let mut app = flow();
    app.type_text("lake");
    app.window(0).close();
    app.click(Role::Button, "Cancel");
    at_step(&mut app, "Step 1 of 3: Where");
    app.window(0).close();
    app.click(Role::Button, "Discard");
    app.expect(Role::Label, "discarded");
}

#[test]
fn quitting_asks_what_closing_asks() {
    let mut app = flow();
    app.type_text("lake");
    app.press("Ctrl+Q");
    app.click(Role::Button, "Cancel");
    at_step(&mut app, "Step 1 of 3: Where");
    app.press("Ctrl+Q");
    app.click(Role::Button, "Discard");
    app.expect(Role::Label, "discarded");
}

#[test]
fn a_flow_in_the_middle_of_its_steps_in_its_variants_and_size_classes() {
    let mut app = flow();
    app.type_text("lake");
    app.press("Enter");
    app.settle();
    app.snapshot_in("flow", Variants::ALL | Variants::SIZE_CLASSES);
}
