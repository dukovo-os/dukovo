// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app reads and writes itself, by the results of a quiz that runs in
//! a window and in a terminal.

use std::path::Path;

use dukui::prelude::*;
use dukui::stored::{self, Folder, Found, NoTurn, SetAside, Turn};
use dukui::testing::TestApp;

#[derive(Stored, Clone, Default)]
#[stored(name = "results")]
struct Results {
    /// The points of each game, the most first.
    best: Vec<u32>,
}

// ANCHOR: Folder
/// The quiz as a window of it begins, read beside the window's thread.
struct Opened {
    folder: Folder,
    results: Results,
    damaged: Vec<Text>,
}

fn open(path: &Path) -> Opened {
    let mut folder = Folder::open(path, "window");
    let results = folder.read().unwrap_or_default();
    // ANCHOR: SetAside
    // What the person is told once.
    let said = |aside: &SetAside| t!("quiz-damaged", name = Text::data(&aside.name));
    let damaged = folder.set_aside().iter().map(said).collect();
    // ANCHOR_END: SetAside
    Opened { folder, results, damaged }
}
// ANCHOR_END: Folder

// ANCHOR: stored-read
fn best(folder: &Path) -> Result<Option<u32>, FileError> {
    // ANCHOR: stored-Found
    let found: Found<Results> = stored::read(folder)?;
    let results = found.value.unwrap_or_default();
    // ANCHOR_END: stored-Found
    Ok(results.best.first().copied())
}
// ANCHOR_END: stored-read

// ANCHOR: stored-write
fn add(folder: &Path, points: u32) -> Result<(), FileError> {
    let mut results: Results = stored::read(folder)?.value.unwrap_or_default();
    results.best.push(points);
    results.best.sort_unstable_by(|one, other| other.cmp(one));
    stored::write(folder, &results)
}
// ANCHOR_END: stored-write

// ANCHOR: Turn
// ANCHOR: NoTurn
/// Keeps the points of a game in the terminal, unless a window has the quiz.
fn keep(folder: &Path, points: u32) -> Result<(), FileError> {
    match Turn::take(folder, "terminal") {
        Ok(turn) => {
            add(folder, points)?;
            turn.let_go();
            Ok(())
        }
        // It is asked to let go. The window writes what it has first.
        Err(NoTurn::Theirs(_)) => Turn::ask(folder, "terminal"),
        Err(NoTurn::Failed(error)) => Err(error),
    }
}
// ANCHOR_END: NoTurn
// ANCHOR_END: Turn

// ANCHOR: data_folder_of
/// `quiz --best` in a terminal, where no window is.
fn say_best() -> dukui::Result {
    let folder = app::data_folder_of("org.example.quiz")?;
    match best(&folder)? {
        Some(points) => println!("The best so far: {points}"),
        None => println!("Nobody has played yet."),
    }
    Ok(())
}
// ANCHOR_END: data_folder_of

/// No test runs it: it is about the folder of the person who runs the tests.
const _: fn() -> dukui::Result = say_best;

struct QuizWindow;

#[derive(Commands)]
enum QuizCommand {}

impl Component for QuizWindow {
    type Command = QuizCommand;

    fn view(&self) -> Element<QuizCommand> {
        Element::empty()
    }

    fn run(&mut self, command: QuizCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[test]
fn a_window_and_a_terminal_take_turns_with_the_results() {
    let test = TestApp::showing(QuizWindow);
    let folder = test.data_folder();
    keep(&folder, 7).expect("nobody else has the quiz");
    keep(&folder, 12).expect("nobody else has the quiz");
    assert_eq!(best(&folder), Ok(Some(12)));

    let mut opened = open(&folder);
    assert_eq!((opened.results.best, opened.damaged.len()), (vec![12, 7], 0));
    keep(&folder, 20).expect("the window is asked");
    assert_eq!(best(&folder), Ok(Some(12)));
    assert_eq!(Turn::asked(&folder).as_deref(), Some("terminal"));
    opened.folder.hand_over("terminal").expect("the window has it").let_go();
    keep(&folder, 20).expect("the window let go");
    assert_eq!(best(&folder), Ok(Some(20)));
}

#[test]
fn damaged_results_are_told_of_once() {
    let test = TestApp::showing(QuizWindow);
    let folder = test.data_folder();
    std::fs::write(folder.join("results.toml"), "best = [").expect("the folder takes a file");
    assert_eq!(open(&folder).damaged.len(), 1);
    assert!(open(&folder).damaged.is_empty());
}
