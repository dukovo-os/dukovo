// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Labeled controls, by the details of a new task.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{choice, form, section, text_field, toggle};

use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Priority {
    Normal,
    High,
}

struct NewTask {
    title: String,
    priority: Priority,
    remind: bool,
}

impl Default for NewTask {
    fn default() -> NewTask {
        NewTask { title: "Water the plants".to_owned(), priority: Priority::Normal, remind: true }
    }
}

#[derive(Commands)]
enum TaskCommand {
    /// Names the task.
    Title(String),
    /// Says how urgent the task is.
    Priority(Priority),
    /// Reminds you when the task is due.
    RemindMe(bool),
}

impl Component for NewTask {
    type Command = TaskCommand;

    fn view(&self) -> Element<TaskCommand> {
        // ANCHOR: form
        form![
            text_field(&self.title, TaskCommand::Title),
            // ANCHOR: section
            section![
                t!("task-when"),
                choice(self.priority, TaskCommand::Priority).combo(),
                toggle(self.remind, TaskCommand::RemindMe),
            ],
            // ANCHOR_END: section
        ]
        // ANCHOR_END: form
        .padding(Space::Margin)
    }

    fn run(&mut self, command: TaskCommand, _cx: &mut Cx<Self>) {
        match command {
            TaskCommand::Title(title) => self.title = title,
            TaskCommand::Priority(priority) => self.priority = priority,
            TaskCommand::RemindMe(remind) => self.remind = remind,
        }
    }
}

#[dukui::preview]
fn form_picture() -> App {
    shown(NewTask::default, 320.0, 160.0)
}

#[dukui::preview]
fn section_picture() -> App {
    form_picture()
}

#[test]
fn each_control_is_named_by_its_label() {
    let mut app = TestApp::showing(NewTask::default());
    app.expect(Role::TextField, "Title");
    app.expect(Role::ComboBox, "Priority");
}
