// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `mends` mode: an app that changes the file of a service,
//! `org.example.mends`, for the boot test `text-system-file`. The test puts
//! this program in a bundle that asks for no folder, so the app has the file
//! that a person chooses and no other.
//!
//! Ctrl+O asks for the file. Ctrl+S puts [`NEW`] where the text says
//! [`OLD`], Ctrl+B adds [`BROKEN`], and either has the text checked by the
//! program that reads the file, and saves it as an administrator when that
//! finds no mistake. Ctrl+Z takes the last save back. It says on the
//! standard output:
//!
//! - `opens a window`;
//! - `has NAME, which is WHOSE` with how the file is saved;
//! - `NAME:LINE: WORDS` for each mistake, and then `not saved: N mistakes`;
//! - `saved NAME` once a text is written, or written back;
//! - `not saved: WHY`, `not checked: WHY`, `cannot read NAME: WHY` and `got
//!   nothing`, when a chooser is closed with no file.

use dukui::layout::Length;
use dukui::{
    App, Attributes, Commands, Component, Cx, Element, FileCheck, FileMistake, FileRef,
    FileRequest, FileSaving, IntoElement, NotChecked, NotSaved, SavedAsAdministrator, Text, button,
    col, row, text,
};

use crate::input::{Say, printing};

/// The app ID, which is the bundle's.
pub const ID: &str = "org.example.mends";

/// What the mode is called on the command line.
pub const MODE: &str = "mends";

/// What a save changes, and to what.
const OLD: &str = "one";
const NEW: &str = "two";

/// A line that no service's file has.
const BROKEN: &str = "discription = \"broken\"\n";

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID).window(|| Mends::saying(printing())).launch().map_err(|error| error.to_string())
}

/// What the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum MendsCommand {
    /// Asks for a file to open.
    Open,
    /// Saves the text with a mistake in it.
    Break,
    /// Changes the text and saves it.
    Save,
    /// Takes the last save back.
    Undo,
    /// The person chose this file, or none.
    Chosen(Option<FileRef>),
    /// This is in the file, and it is saved so.
    Read(FileRef, Result<(String, FileSaving), String>),
    /// What the program that reads the file says of the text.
    Checked(String, Result<Vec<FileMistake>, NotChecked>),
    /// The file was saved, or why it was not.
    Saved(Result<SavedAsAdministrator, NotSaved>),
}

impl Commands for MendsCommand {
    fn id(&self) -> &'static str {
        match self {
            MendsCommand::Open => "mends.open",
            MendsCommand::Break => "mends.break",
            MendsCommand::Save => "mends.save",
            MendsCommand::Undo => "mends.undo",
            MendsCommand::Chosen(_) => "mends.chosen",
            MendsCommand::Read(..) => "mends.read",
            MendsCommand::Checked(..) => "mends.checked",
            MendsCommand::Saved(_) => "mends.saved",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            MendsCommand::Open => Attributes::new().shortcuts(&["Ctrl+O"]),
            MendsCommand::Break => Attributes::new().shortcuts(&["Ctrl+B"]),
            MendsCommand::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            MendsCommand::Undo => Attributes::new().shortcuts(&["Ctrl+Z"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            MendsCommand::Open => "Open",
            MendsCommand::Break => "Break",
            MendsCommand::Save => "Save",
            MendsCommand::Undo => "Undo",
            _ => return None,
        }))
    }
}

/// The app's window.
pub struct Mends {
    say: Say,
    file: Option<FileRef>,
    /// The text as the app read it.
    text: String,
    saved: Option<SavedAsAdministrator>,
}

impl Mends {
    fn saying(say: Say) -> Mends {
        say("opens a window");
        Mends { say, file: None, text: String::new(), saved: None }
    }

    /// The name of the file that the app has.
    fn name(&self) -> String {
        self.file.as_ref().map_or_else(|| "No file".to_owned(), FileRef::name)
    }

    /// Has `text` checked, to be saved when it has no mistake.
    fn check(&self, text: String, cx: &mut Cx<Mends>) {
        let name = self.name();
        let service = name.strip_suffix(".toml").unwrap_or(&name).to_owned();
        let bytes = text.clone();
        cx.check_file(FileCheck::Service(service), bytes, |said| MendsCommand::Checked(text, said));
    }

    /// Saves `text`, of which the check said `mistakes`.
    fn save(&self, text: String, mistakes: &[FileMistake], cx: &mut Cx<Mends>) {
        let Some(file) = &self.file else { return };
        if mistakes.is_empty() {
            cx.save_as_administrator(file, text, MendsCommand::Saved);
            return;
        }
        for mistake in mistakes {
            let line = mistake.line.unwrap_or_default();
            (self.say)(&format!("{}:{line}: {}", self.name(), mistake.words));
        }
        (self.say)(&format!("not saved: {} mistakes", mistakes.len()));
    }
}

/// What is in `file`, and how it is saved.
fn found(file: &FileRef) -> Result<(String, FileSaving), String> {
    let bytes = file.read_blocking().map_err(|error| error.to_string())?;
    let saving = file.saving_blocking().map_err(|error| error.to_string())?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), saving))
}

impl Component for Mends {
    type Command = MendsCommand;

    fn view(&self) -> Element<MendsCommand> {
        let text = col![text(Text::data(&self.name())), text(Text::data(&self.text))]
            .width(Length::Fill)
            .height(Length::Fill);
        let buttons = row![
            button(MendsCommand::Open),
            button(MendsCommand::Break),
            button(MendsCommand::Save),
            button(MendsCommand::Undo),
        ];
        col![buttons, text].into_element()
    }

    fn run(&mut self, command: MendsCommand, cx: &mut Cx<Mends>) {
        match command {
            MendsCommand::Open => cx.choose_file(FileRequest::open(), MendsCommand::Chosen),
            MendsCommand::Break => self.check(format!("{}{BROKEN}", self.text), cx),
            MendsCommand::Save => self.check(self.text.replace(OLD, NEW), cx),
            MendsCommand::Undo => {
                if let Some(saved) = &self.saved {
                    cx.undo_as_administrator(saved, MendsCommand::Saved);
                }
            }
            MendsCommand::Chosen(Some(file)) => {
                let of = file.clone();
                cx.spawn_blocking(move || found(&of), |found| MendsCommand::Read(file, found));
            }
            MendsCommand::Chosen(None) => (self.say)("got nothing"),
            MendsCommand::Read(file, Ok((text, saving))) => {
                (self.say)(&format!("has {}, which is {saving:?}", file.name()));
                self.text = text;
                self.file = Some(file);
            }
            MendsCommand::Read(file, Err(why)) => {
                (self.say)(&format!("cannot read {}: {why}", file.name()));
            }
            MendsCommand::Checked(text, Ok(mistakes)) => self.save(text, &mistakes, cx),
            MendsCommand::Checked(_, Err(why)) => (self.say)(&format!("not checked: {why:?}")),
            MendsCommand::Saved(Ok(saved)) => {
                (self.say)(&format!("saved {}", saved.file().name()));
                self.saved = Some(saved);
            }
            MendsCommand::Saved(Err(why)) => (self.say)(&format!("not saved: {why:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use dukui::testing::{AdministratorQuestion, TestApp};

    use super::*;

    type Lines = Rc<RefCell<Vec<String>>>;

    const TEXT: &str = "description = \"Says one\"\n";

    /// The app with the file of a service of the test's own.
    fn mends(name: &str) -> (TestApp, Lines, PathBuf) {
        let folder = std::env::temp_dir().join(format!("mends-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("web.toml"), TEXT).unwrap();
        let lines = Lines::default();
        let said = Rc::clone(&lines);
        let say: Say = Rc::new(move |line| said.borrow_mut().push(line.to_owned()));
        let mut app = TestApp::showing(Mends::saying(say));
        app.press("Ctrl+O");
        app.answer_file_chooser([folder.join("web.toml")]);
        app.settle();
        assert_eq!(lines.take(), ["opens a window", "has web.toml, which is Freely"]);
        (app, lines, folder)
    }

    #[test]
    fn a_text_with_a_mistake_is_not_saved_and_the_mistake_is_said() {
        let (mut app, lines, folder) = mends("broken");
        app.press("Ctrl+B");
        app.settle();
        let (check, text) = app.check_question().expect("a check");
        assert_eq!(check, FileCheck::Service("web".into()));
        assert_eq!(text, format!("{TEXT}{BROKEN}").into_bytes());
        let mistake = FileMistake { line: Some(2), column: Some(1), words: "no setting".into() };
        app.answer_check(Ok(vec![mistake]));
        app.settle();
        assert_eq!(lines.take(), ["web.toml:2: no setting", "not saved: 1 mistakes"]);
        assert_eq!(app.administrator_question(), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_text_without_a_mistake_is_saved_and_taken_back() {
        let (mut app, lines, folder) = mends("saved");
        app.press("Ctrl+S");
        app.settle();
        app.answer_check(Ok(Vec::new()));
        app.settle();
        assert!(matches!(app.administrator_question(), Some(AdministratorQuestion::Save(..))));
        app.answer_administrator(Ok(()));
        app.settle();
        assert_eq!(lines.take(), ["saved web.toml"]);
        let there = || std::fs::read_to_string(folder.join("web.toml")).unwrap();
        assert_eq!(there(), "description = \"Says two\"\n");
        app.press("Ctrl+Z");
        app.settle();
        assert!(matches!(app.administrator_question(), Some(AdministratorQuestion::Undo(_))));
        app.answer_administrator(Ok(()));
        app.settle();
        assert_eq!(lines.take(), ["saved web.toml"]);
        assert_eq!(there(), TEXT);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
