// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Queries, prompts and names, by a box of notes.

use std::collections::BTreeMap;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, json};
use dukui::{Query, queries};

use crate::shown;

#[derive(Default)]
struct Notebook {
    notes: BTreeMap<u64, String>,
}

// ANCHOR: QueryValue
#[derive(QueryValue)]
struct Totals {
    notes: u32,
    words: u32,
}
// ANCHOR_END: QueryValue

// ANCHOR: Later
// ANCHOR: queries
#[queries]
impl Notebook {
    /// The text of one note.
    fn text(&self, note: u64) -> Result<String, Text> {
        self.notes.get(&note).cloned().ok_or_else(|| t!("notebook-gone"))
    }

    /// How many notes and words there are, counted in a task.
    fn totals(&self) -> Later<Totals> {
        let notes: Vec<String> = self.notes.values().cloned().collect();
        Later::spawn(async move {
            let words = notes.iter().map(|text| text.split_whitespace().count()).sum::<usize>();
            Totals { notes: notes.len() as u32, words: words as u32 }
        })
    }
}
// ANCHOR_END: queries
// ANCHOR_END: Later

// ANCHOR: Prompt
#[dukui::prompts]
impl Notebook {
    /// Asks for a summary of a note.
    fn summarize(&self, note: u64) -> Prompt {
        Prompt::new().query(Notebook::TEXT, note).user(t!("notebook-ask"))
    }
}
// ANCHOR_END: Prompt

// ANCHOR: Names
impl Names<u64> for Notebook {
    fn name(&self, note: &u64) -> Option<Text> {
        self.notes.get(note).map(|text| Text::data(text))
    }
}
// ANCHOR_END: Names

// ANCHOR: Query
/// The ID a client asks a query by, such as `notebook.text`.
fn id_of<A, R>(query: Query<A, R>) -> String {
    query.id()
}
// ANCHOR_END: Query

#[derive(Commands)]
#[commands(component = Notebook)]
enum NotebookCommand {
    /// Adds a note.
    Add,
}

impl Component for Notebook {
    type Command = NotebookCommand;

    fn view(&self) -> Element<NotebookCommand> {
        col![text(t!("notebook-count", count = self.notes.len())), button(NotebookCommand::Add)]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: NotebookCommand, _cx: &mut Cx<Self>) {
        match command {
            NotebookCommand::Add => {
                let next = self.notes.len() as u64 + 1;
                self.notes.insert(next, format!("Note {next}"));
            }
        }
    }

    fn declare(d: &mut Declare<Self>) {
        d.names::<u64>().queries().prompts();
    }
}

#[dukui::preview]
fn queries_picture() -> App {
    shown(Notebook::default, 320.0, 120.0)
}

#[test]
fn a_client_reads_a_note() {
    let mut app = TestApp::showing(Notebook::default());
    app.click(Role::Button, "Add note");
    let text = app.query_id::<String>("notebook.text", json!({ "note": 1 }));
    assert_eq!(text, Ok("Note 1".to_owned()));
    assert_eq!(id_of(Notebook::TEXT), "notebook.text");
}
