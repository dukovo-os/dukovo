//! The window in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use dukui::system;

use super::*;

/// The app with a task for each of `titles`, of which every third is done,
/// and with `filter` typed.
fn holding(titles: &[&str], filter: &'static str) -> App {
    let numbered = (1..).zip(titles);
    let tasks: Vec<Task> = numbered
        .map(|(number, title)| Task {
            number,
            title: (*title).into(),
            added: system::now(),
            done: number % 3 == 0,
        })
        .collect();
    let last = tasks.last().map_or(0, |task| task.number);
    app()
        .model(Tasks { tasks, last })
        .window(move || TasksWindow {
            filter: filter.into(),
            ..TasksWindow::new()
        })
}

const TITLES: [&str; 6] = [
    "Water the plants",
    "Call the bakery",
    "Return the books to the library",
    "Find out why the light in the hall goes out by itself, and whom to ask to mend it",
    "Pack",
    "Buy tickets for the train to the coast",
];

#[dukui::preview]
fn no_tasks() -> App {
    holding(&[], "")
}

#[dukui::preview(page)]
fn some_tasks() -> App {
    holding(&TITLES, "")
}

#[dukui::preview]
fn many_tasks() -> App {
    holding(&TITLES.repeat(30), "")
}

#[dukui::preview]
fn a_filter_that_finds_nothing() -> App {
    holding(&TITLES, "elephant")
}
