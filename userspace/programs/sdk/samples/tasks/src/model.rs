//! The tasks themselves: a stored model, which DukUI writes to `tasks.toml`
//! in the app's data folder after each change and reads at the next start.

use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};

/// The most tasks in the list: far more than a person keeps, and a bound on
/// what the file can grow to.
pub const MOST_TASKS: usize = 1000;

/// The most characters in a task's title.
pub const MOST_TITLE: usize = 200;

/// One thing to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
pub struct Task {
    pub number: u32,
    pub title: String,
    pub added: DateTime,
    pub done: bool,
}

/// What a person, a script or a client can do with the list.
#[derive(Commands)]
#[commands(model = Tasks, prefix = "task")]
pub enum TaskCommand {
    /// Adds a task.
    Add { title: String },
    /// Marks tasks as done.
    Finish { tasks: Keys<u32> },
    /// Marks finished tasks as still to do.
    Reopen { tasks: Keys<u32> },
    /// Deletes tasks. Undo puts them back.
    #[command(standard = Delete)]
    Delete { tasks: Keys<u32> },
    /// Deletes every finished task. Undo puts them back.
    #[command(destructive)]
    ClearFinished,
    /// Puts deleted tasks back.
    #[command(internal)]
    Restore(Vec<Task>),
}

/// The list, in the order the tasks were added.
#[derive(Stored, Clone, Default)]
#[stored(name = "tasks")]
pub struct Tasks {
    pub tasks: Vec<Task>,
    /// The highest number a task has had, which no new one takes again.
    pub last: u32,
}

impl Tasks {
    pub fn task(&self, number: u32) -> Option<&Task> {
        self.tasks.iter().find(|task| task.number == number)
    }

    /// Takes away the tasks `wanted` holds, and has Undo put them back.
    fn delete(&mut self, wanted: impl Fn(&Task) -> bool, cx: &mut ModelCx<Tasks>) {
        let (gone, kept): (Vec<Task>, Vec<Task>) = std::mem::take(&mut self.tasks)
            .into_iter()
            .partition(wanted);
        self.tasks = kept;
        cx.undo(TaskCommand::Restore(gone));
    }

    /// Marks `numbers` as `done`, and gives those that were not.
    fn mark(&mut self, numbers: &Keys<u32>, done: bool) -> Keys<u32> {
        let mut changed = Vec::new();
        for task in &mut self.tasks {
            if task.done != done && numbers.contains(&task.number) {
                task.done = done;
                changed.push(task.number);
            }
        }
        changed.into_iter().collect()
    }
}

/// A title as it is kept: no control characters, no spaces at its ends and no
/// longer than a title may be.
pub fn tidy(title: &str) -> String {
    let words: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(MOST_TITLE)
        .collect();
    words.trim().to_string()
}

impl Model for Tasks {
    type Command = TaskCommand;

    fn run(&mut self, command: TaskCommand, cx: &mut ModelCx<Tasks>) {
        match command {
            TaskCommand::Add { title } => {
                self.last = self.last.saturating_add(1);
                let number = self.last;
                let task = Task {
                    number,
                    title: tidy(&title),
                    added: cx.now(),
                    done: false,
                };
                self.tasks.push(task);
                cx.undo(TaskCommand::Delete {
                    tasks: [number].into_iter().collect(),
                });
            }
            TaskCommand::Finish { tasks } => {
                let changed = self.mark(&tasks, true);
                cx.undo(TaskCommand::Reopen { tasks: changed });
            }
            TaskCommand::Reopen { tasks } => {
                let changed = self.mark(&tasks, false);
                cx.undo(TaskCommand::Finish { tasks: changed });
            }
            TaskCommand::Delete { tasks } => {
                self.delete(|task| tasks.contains(&task.number), cx);
            }
            TaskCommand::ClearFinished => self.delete(|task| task.done, cx),
            TaskCommand::Restore(tasks) => {
                let numbers = tasks.iter().map(|task| task.number).collect();
                self.tasks.extend(tasks);
                self.tasks.sort_by_key(|task| task.number);
                cx.undo(TaskCommand::Delete { tasks: numbers });
            }
        }
    }

    fn command_state(&self, command: &TaskCommand) -> CommandState {
        let none_of = |numbers: &Keys<u32>, done: bool| {
            !self
                .tasks
                .iter()
                .any(|task| task.done == done && numbers.contains(&task.number))
        };
        match command {
            TaskCommand::Add { title } if tidy(title).is_empty() => {
                CommandState::unavailable(t!("tasks-no-title"))
            }
            TaskCommand::Add { .. } if self.tasks.len() >= MOST_TASKS => {
                CommandState::unavailable(t!("tasks-full"))
            }
            TaskCommand::Finish { tasks } if none_of(tasks, false) => {
                CommandState::unavailable(t!("tasks-nothing-to-finish"))
            }
            TaskCommand::Reopen { tasks } if none_of(tasks, true) => {
                CommandState::unavailable(t!("tasks-nothing-to-reopen"))
            }
            TaskCommand::Delete { tasks } if tasks.is_empty() => {
                CommandState::unavailable(t!("tasks-nothing-selected"))
            }
            TaskCommand::ClearFinished if !self.tasks.iter().any(|task| task.done) => {
                CommandState::unavailable(t!("tasks-none-finished"))
            }
            _ => CommandState::available(),
        }
    }
}
