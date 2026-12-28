// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A component and what its `run` asks for, by a list of tasks.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: Component
#[derive(Default)]
struct Chores {
    open: Vec<String>,
    typed: String,
}

#[derive(Commands)]
enum ChoreCommand {
    /// Types the task to add.
    #[command(view)]
    Type(String),
    /// Adds the typed task.
    Add,
    /// Finishes the oldest task.
    Finish,
    /// Puts a finished task back.
    #[command(internal)]
    Reopen(String),
}

impl Component for Chores {
    type Command = ChoreCommand;

    fn view(&self) -> Element<ChoreCommand> {
        col![
            text_field(&self.typed, ChoreCommand::Type)
                .placeholder(t!("chore-hint"))
                .on_submit(ChoreCommand::Add)
                .id("task"),
            count_line(self.open.len()),
            row![button(ChoreCommand::Add).primary(), button(ChoreCommand::Finish)],
            much_to_do(self.open.len()),
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: Cx
    fn run(&mut self, command: ChoreCommand, cx: &mut Cx<Self>) {
        match command {
            ChoreCommand::Type(words) => self.typed = words,
            ChoreCommand::Add => {
                self.open.push(std::mem::take(&mut self.typed));
                cx.focus("task");
            }
            ChoreCommand::Finish => {
                let done = self.open.remove(0);
                cx.offer_undo(t!("chore-finished", title = done.as_str()));
                cx.undo(ChoreCommand::Reopen(done));
            }
            ChoreCommand::Reopen(title) => {
                self.open.insert(0, title);
                cx.undo(ChoreCommand::Finish);
            }
        }
    }
    // ANCHOR_END: Cx

    fn command_state(&self, command: &ChoreCommand) -> CommandState {
        match command {
            ChoreCommand::Add if self.typed.is_empty() => {
                CommandState::unavailable(t!("chore-nothing-typed"))
            }
            ChoreCommand::Finish if self.open.is_empty() => {
                CommandState::unavailable(t!("chore-none"))
            }
            _ => CommandState::available(),
        }
    }
}
// ANCHOR_END: Component

// ANCHOR: IntoElement
/// A line any component's view can hold.
fn count_line<C>(open: usize) -> impl IntoElement<C> {
    text(t!("chore-count", count = open)).caption()
}
// ANCHOR_END: IntoElement

// ANCHOR: Element
/// Each arm shows something of another type, so each makes it an `Element`.
fn much_to_do<C>(open: usize) -> Element<C> {
    match open {
        0..5 => Element::empty(),
        5..10 => text(t!("chore-many")).caption().into_element(),
        _ => {
            row![icon("dialog-warning", t!("chore-warning")), text(t!("chore-many"))].into_element()
        }
    }
}
// ANCHOR_END: Element

#[dukui::preview]
fn component_picture() -> App {
    shown(Chores::default, 320.0, 200.0)
}

#[test]
fn a_typed_task_can_be_finished() {
    let mut app = TestApp::showing(Chores::default());
    app.click(Role::TextField, "New task");
    app.type_text("Water the plants");
    app.press("Enter");
    app.expect(Role::Label, "1 task to do");
    app.click(Role::Button, "Finish task");
    app.expect(Role::Label, "No tasks to do");
    app.press("Ctrl+Z");
    app.expect(Role::Label, "1 task to do");
}

#[test]
fn many_tasks_are_remarked_on() {
    let mut app = TestApp::showing(Chores::default());
    app.click(Role::TextField, "New task");
    for _ in 0..5 {
        app.type_text("Water the plants");
        app.press("Enter");
    }
    app.expect(Role::Label, "That is a lot for one day.");
}
