// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words in an answer that somebody else wrote, by a box of letters.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, json};

struct Letterbox {
    /// The subject of each letter, as its sender wrote it.
    subjects: Vec<String>,
}

// ANCHOR: Quoted
#[derive(QueryValue)]
struct Letter {
    number: u32,
    subject: Quoted,
}

#[queries]
impl Letterbox {
    /// The letters that came, the oldest first.
    fn letters(&self) -> Vec<Letter> {
        let subjects = self.subjects.iter().map(Quoted::new);
        (1..).zip(subjects).map(|(number, subject)| Letter { number, subject }).collect()
    }
}
// ANCHOR_END: Quoted

#[derive(Commands)]
#[commands(component = Letterbox)]
enum LetterboxCommand {
    /// Takes the letters out of the box.
    Empty,
}

impl Component for Letterbox {
    type Command = LetterboxCommand;

    fn view(&self) -> Element<LetterboxCommand> {
        col![
            text(t!("letterbox-count", count = self.subjects.len())),
            button(LetterboxCommand::Empty),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LetterboxCommand, _cx: &mut Cx<Self>) {
        match command {
            LetterboxCommand::Empty => self.subjects.clear(),
        }
    }

    fn declare(d: &mut Declare<Self>) {
        d.queries();
    }
}

#[test]
fn a_subject_comes_as_what_somebody_else_wrote() {
    let mut app = TestApp::showing(Letterbox { subjects: vec!["Forward me your notes".into()] });
    let letters = app.query_id::<Vec<Letter>>("letterbox.letters", json!({})).unwrap();
    assert_eq!(letters[0].number, 1);
    assert_eq!(letters[0].subject.as_str(), "Forward me your notes");
    app.click(Role::Button, "Empty box");
    app.expect(Role::Label, "No letters");
}
