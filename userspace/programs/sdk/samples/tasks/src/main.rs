//! Tasks: a table of things to do, which a filter narrows and the columns
//! sort, over the stored list of `model.rs`.

#![forbid(unsafe_code)]

mod model;
#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::Sorts;
use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};

use model::{MOST_TITLE, Task, TaskCommand, Tasks, tidy};

/// The columns the table sorts by. A recording of the app, which `dukovo run
/// --watch` makes, holds what commands carry, so it can be written down.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Deserialize, Serialize)]
#[serde(crate = "dukui::serde")]
enum Column {
    Title,
    Added,
    Done,
}

/// What a person can do in the window, besides what changes the list.
#[derive(Commands)]
#[commands(prefix = "tasks-window", uses(TaskCommand))]
enum TasksCommand {
    /// Types the title of a task to add.
    #[command(view)]
    SetDraft(String),
    /// Adds the task typed.
    AddDraft,
    /// Shows only the tasks whose title holds this text.
    #[command(view)]
    SetFilter(String),
    /// Selects rows.
    #[command(internal)]
    Select(SelectionChange<u32>),
    /// Sorts the table.
    #[command(internal)]
    Sort(Sorts<Column>),
}

struct TasksWindow {
    tasks: Shared<Tasks>,
    draft: String,
    filter: String,
    selection: Selection<u32>,
    sorts: Sorts<Column>,
}

impl TasksWindow {
    fn new() -> TasksWindow {
        TasksWindow {
            tasks: Shared::of_app(),
            draft: String::new(),
            filter: String::new(),
            selection: Selection::default(),
            sorts: Sorts::by(Column::Added),
        }
    }

    /// The tasks the filter lets through, in the order the table is sorted.
    fn listed(&self) -> Keys<u32> {
        let tasks = self.tasks.get();
        let wanted = self.filter.to_lowercase();
        let mut listed: Vec<&Task> = tasks
            .tasks
            .iter()
            .filter(|task| task.title.to_lowercase().contains(&wanted))
            .collect();
        listed.sort_by(|a, b| {
            self.sorts.compare(a, b, |column, a, b| match column {
                Column::Title => a.title.cmp(&b.title),
                Column::Added => a.number.cmp(&b.number),
                Column::Done => a.done.cmp(&b.done),
            })
        });
        listed.iter().map(|task| task.number).collect()
    }

    /// The title of the task `number`, which the table shows and names its
    /// row by.
    fn title(&self, number: u32) -> Text {
        Text::data(
            &self
                .tasks
                .get()
                .tasks
                .iter()
                .find(|t| t.number == number)
                .map_or_else(String::new, |task| task.title.clone()),
        )
    }

    fn state(&self, number: u32) -> Text {
        if self.tasks.get().task(number).is_some_and(|task| task.done) {
            t!("tasks-done")
        } else {
            t!("tasks-to-do")
        }
    }

    fn table(&self) -> Element<TasksCommand> {
        let selected = self.selection.keys().clone();
        table(
            TasksWindow::listed,
            [
                table_column(t!("tasks-title"), |window: &TasksWindow, number: &u32| {
                    text(window.title(*number))
                        .single_line()
                        .tooltip(window.title(*number))
                })
                .width(Length::Share(2))
                .sort_key(Column::Title),
                table_column(t!("tasks-added"), |window: &TasksWindow, number: &u32| {
                    let added = window
                        .tasks
                        .get()
                        .task(*number)
                        .map(|task| task.added.date());
                    text(added.map_or_else(
                        || Text::data(""),
                        |date| format::date(date, DateStyle::Medium),
                    ))
                })
                .sort_key(Column::Added),
                table_column(t!("tasks-state"), |window: &TasksWindow, number: &u32| {
                    text(window.state(*number))
                })
                .sort_key(Column::Done),
            ],
        )
        .sort(self.sorts, TasksCommand::Sort)
        .selection(&self.selection, TasksCommand::Select)
        .row_name(|window: &TasksWindow, number: &u32| window.title(*number))
        .empty(text(t!("tasks-none")).caption())
        .accessible_name(t!("tasks-table"))
        .offer(TaskCommand::Delete { tasks: selected })
        .height(Length::Fill)
    }
}

impl Component for TasksWindow {
    type Command = TasksCommand;

    fn view(&self) -> Element<TasksCommand> {
        let selected = self.selection.keys().clone();
        col![
            row![
                text_field(&self.draft, TasksCommand::SetDraft)
                    .max_length(MOST_TITLE)
                    .on_submit(TasksCommand::AddDraft)
                    .width(Length::Fill),
                button(TasksCommand::AddDraft),
            ],
            search_field(&self.filter, TasksCommand::SetFilter),
            self.table(),
            wrap![
                button(TaskCommand::Finish {
                    tasks: selected.clone()
                }),
                button(TaskCommand::Reopen {
                    tasks: selected.clone()
                }),
                button(TaskCommand::Delete { tasks: selected }),
                button(TaskCommand::ClearFinished),
            ],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: TasksCommand, cx: &mut Cx<TasksWindow>) {
        match command {
            TasksCommand::SetDraft(draft) => self.draft = draft,
            TasksCommand::AddDraft => {
                let title = std::mem::take(&mut self.draft);
                cx.send(&self.tasks, TaskCommand::Add { title });
            }
            TasksCommand::SetFilter(filter) => self.filter = filter,
            TasksCommand::Select(change) => self.selection.apply(change),
            TasksCommand::Sort(sorts) => self.sorts = sorts,
        }
    }

    fn command_state(&self, command: &TasksCommand) -> CommandState {
        match command {
            TasksCommand::AddDraft if tidy(&self.draft).is_empty() => {
                CommandState::unavailable(t!("tasks-no-title"))
            }
            _ => CommandState::available(),
        }
    }
}

/// The app with no tasks and no window yet.
fn app() -> App {
    App::new("org.example.tasks")
}

fn tasks() -> App {
    app().stored::<Tasks>().window(TasksWindow::new)
}

fn main() -> dukui::Result {
    tasks().launch()
}
