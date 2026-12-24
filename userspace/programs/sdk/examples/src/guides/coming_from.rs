// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The task list of the "Coming from" pages.

use dukui::access::Role;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: use
use dukui::prelude::*;
// ANCHOR_END: use

// ANCHOR: app
#[derive(Default)]
struct Tasks {
    tasks: Vec<(String, bool)>,
    draft: String,
}

#[derive(Commands)]
#[commands(prefix = "coming-from")]
enum TaskCommand {
    /// Types the title of a task to add.
    #[command(view)]
    SetDraft(String),
    /// Adds the task typed.
    Add,
    /// Checks a task off, or unchecks it.
    SetDone {
        task: u32,
        #[value]
        done: bool,
    },
}

impl Component for Tasks {
    type Command = TaskCommand;

    fn view(&self) -> Element<TaskCommand> {
        let left = self.tasks.iter().filter(|(_, done)| !done).count();
        let tasks = (0u32..).zip(&self.tasks).map(|(task, (title, done))| {
            let check = toggle(*done, move |done| TaskCommand::SetDone { task, done });
            row![check, text(Text::data(title))].accessible_name(Text::data(title)).key(task)
        });
        let field = text_field(&self.draft, TaskCommand::SetDraft).on_submit(TaskCommand::Add);
        col![
            row![field.width(Length::Fill), button(TaskCommand::Add)],
            scroll(col(tasks)).height(Length::Fill),
            text(t!("coming-from-left", count = left)),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: TaskCommand, cx: &mut Cx<Self>) {
        match command {
            TaskCommand::SetDraft(draft) => self.draft = draft,
            TaskCommand::Add => self.tasks.push((std::mem::take(&mut self.draft), false)),
            TaskCommand::SetDone { task, done } => {
                let Some(found) = self.tasks.get_mut(task as usize) else { return };
                found.1 = done;
                cx.undo(TaskCommand::SetDone { task, done: !done });
            }
        }
    }

    fn command_state(&self, command: &TaskCommand) -> CommandState {
        if matches!(command, TaskCommand::Add) && self.draft.trim().is_empty() {
            return CommandState::unavailable(t!("coming-from-empty"));
        }
        CommandState::available()
    }
}
// ANCHOR_END: app

/// Three tasks, one of them done.
fn three_tasks() -> Tasks {
    let tasks = [("Water the plants", true), ("Call the bakery", false), ("Pack for Oslo", false)];
    Tasks { tasks: tasks.map(|(title, done)| (title.to_owned(), done)).into(), ..Tasks::default() }
}

// ANCHOR: page
#[dukui::preview(page)]
fn some_tasks() -> Tasks {
    three_tasks()
}
// ANCHOR_END: page

#[dukui::preview]
fn app_picture() -> App {
    shown(three_tasks, 320.0, 240.0)
}

#[test]
fn enter_adds_a_task_and_the_check_box_finishes_it() {
    let mut app = TestApp::showing(Tasks::default());
    assert!(!app.find(Role::Button, "Add").is_enabled());
    app.click(Role::TextField, "New task");
    app.press("Enter");
    app.expect(Role::Label, "0 left");
    app.type_text("Water the plants");
    app.press("Enter");
    app.expect(Role::Label, "1 left");
    app.click(Role::CheckBox, "Done");
    app.expect(Role::Label, "0 left");
    app.press("Ctrl+Z");
    app.expect(Role::Label, "1 left");
    app.check_accessibility();
}
