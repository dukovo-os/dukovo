// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An editor of code and what an app marks in it, by the route that a small
//! robot follows.

use std::ops::Range;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Edit, TextDocument};

use crate::reference::roles;
use crate::shown;

/// The words that the robot knows.
const WORDS: [&str; 4] = ["go", "turn", "repeat", "end"];

struct Robot {
    text: TextDocument,
    colors: Decorations,
    mistakes: Diagnostics<RobotCommand>,
    stops: GutterMarks<RobotCommand>,
}

#[derive(Commands)]
enum RobotCommand {
    /// Changes the route.
    #[command(internal)]
    Edit(Edit),
    /// Writes the word that was meant.
    Correct,
    /// Has the robot go on where it waited.
    GoOn,
}

/// The first word of each line of `text`, with where it is.
fn first_words(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut start = 0;
    text.split_inclusive('\n').filter_map(move |line| {
        let word = line.split_whitespace().next();
        let at = start + (line.len() - line.trim_start().len());
        start += line.len();
        word.map(|word| (at..at + word.len(), word))
    })
}

// ANCHOR: Decoration
// ANCHOR: Decorations
fn colors(document: &TextDocument, text: &str) -> Decorations {
    let known = first_words(text).filter(|(_, word)| WORDS.contains(word));
    Decorations::new(document, known.map(|(range, _)| Decoration::new(range).color(Token::Link)))
}
// ANCHOR_END: Decorations
// ANCHOR_END: Decoration

// ANCHOR: Diagnostic
// ANCHOR: Diagnostics
// ANCHOR: Severity
fn mistakes(document: &TextDocument, text: &str) -> Diagnostics<RobotCommand> {
    let unknown = first_words(text).filter(|(_, word)| !WORDS.contains(word));
    let found = unknown.map(|(range, _)| {
        Diagnostic::new(range, Severity::Mistake, t!("robot-unknown")).fix(RobotCommand::Correct)
    });
    Diagnostics::new(document, found)
}
// ANCHOR_END: Severity
// ANCHOR_END: Diagnostics
// ANCHOR_END: Diagnostic

// ANCHOR: GutterMark
// ANCHOR: GutterMarks
/// A sign beside the line where the robot waits.
fn waits(document: &TextDocument, at: usize) -> GutterMarks<RobotCommand> {
    let sign = GutterMark::new(at, "media-playback-pause", t!("robot-waits"));
    GutterMarks::new(document, [sign.command(RobotCommand::GoOn)])
}
// ANCHOR_END: GutterMarks
// ANCHOR_END: GutterMark

impl Robot {
    fn new(text: &str) -> Robot {
        let document = TextDocument::from(text);
        let waits_at = text.find("turn").unwrap_or_default();
        Robot {
            colors: colors(&document, text),
            mistakes: mistakes(&document, text),
            stops: waits(&document, waits_at),
            text: document,
        }
    }
}

impl Component for Robot {
    type Command = RobotCommand;

    fn view(&self) -> Element<RobotCommand> {
        // ANCHOR: code_editor
        // ANCHOR: Folds
        // ANCHOR: Indent
        let editor = code_editor(&self.text, RobotCommand::Edit)
            .accessible_name(t!("robot-name"))
            .decorations(&self.colors)
            .diagnostics(&self.mistakes)
            .gutter(&self.stops)
            .line_numbers(true)
            .folds(&Folds::by_indentation())
            .indent(Indent::of(&self.text));
        // ANCHOR_END: Indent
        // ANCHOR_END: Folds
        // ANCHOR_END: code_editor
        editor.into_element()
    }

    fn run(&mut self, command: RobotCommand, cx: &mut Cx<Self>) {
        match command {
            RobotCommand::Edit(edit) => {
                if let Ok(undo) = self.text.apply(edit) {
                    cx.undo(RobotCommand::Edit(undo));
                }
                let text = self.text.to_string();
                self.colors = colors(&self.text, &text);
                self.mistakes = mistakes(&self.text, &text);
            }
            RobotCommand::Correct => {
                if let Some(at) = self.text.to_string().find("trun") {
                    self.run(RobotCommand::Edit(Edit::replace(at..at + 4, "turn")), cx);
                }
            }
            RobotCommand::GoOn => self.stops = GutterMarks::new(&self.text, []),
        }
    }
}

fn route() -> Robot {
    Robot::new("go 3\nturn left\nrepeat 4\n    go 1\n    trun right\nend\n")
}

#[dukui::preview]
fn code_editor_picture() -> App {
    shown(route, 320.0, 180.0)
}

#[dukui::preview]
fn diagnostic_picture() -> App {
    code_editor_picture()
}

#[test]
fn a_mistake_is_found_and_mended() {
    let mut app = TestApp::showing(route());
    app.run(RobotCommand::Correct);
    assert!(app.find(Role::TextField, "Route").value().contains("    turn right"));
}

#[test]
fn an_editor_of_code_is_read_as_a_field() {
    let mut app = TestApp::new(code_editor_picture());
    roles::hold(&mut app, &[("code_editor", Role::TextField, "Route")]);
}
