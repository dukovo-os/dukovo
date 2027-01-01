// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An editor of a file of the system's, with a test's administrator.

use std::time::{Duration, Instant};

use super::{AdministratorQuestion, TestApp, TestFile, file_ref};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    App, Attributes, Commands, Component, Cx, FileCheck, FileMistake, FileRef, FileSaving,
    NeverSaved, NotChecked, NotSaved, Origin, Reason, SavedAsAdministrator, Text, button, col,
    text,
};

struct Editor {
    file: FileRef,
    said: String,
    saved: Option<SavedAsAdministrator>,
}

#[derive(Clone, Debug, PartialEq)]
enum Edit {
    Save,
    Saved(Result<SavedAsAdministrator, NotSaved>),
    Undo,
    Check,
    Checked(Result<Vec<FileMistake>, NotChecked>),
    Stop,
}

impl Commands for Edit {
    fn id(&self) -> &'static str {
        match self {
            Edit::Save => "edit.save",
            Edit::Saved(_) => "edit.saved",
            Edit::Undo => "edit.undo",
            Edit::Check => "edit.check",
            Edit::Checked(_) => "edit.checked",
            Edit::Stop => "edit.stop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Edit::Save => "Save",
            Edit::Undo => "Undo",
            Edit::Check => "Check",
            Edit::Stop => "Stop",
            Edit::Saved(_) | Edit::Checked(_) => return None,
        }))
    }
}

impl Component for Editor {
    type Command = Edit;

    fn view(&self) -> Element<Edit> {
        let buttons = [Edit::Save, Edit::Undo, Edit::Check, Edit::Stop].map(button);
        let [save, undo, check, stop] = buttons;
        col![text(self.said.clone()), save, undo, check, stop].into_element()
    }

    fn run(&mut self, command: Edit, cx: &mut Cx<Editor>) {
        match command {
            Edit::Save => {
                cx.save_as_administrator(&self.file, "two", Edit::Saved).latest("save");
            }
            Edit::Undo => {
                if let Some(saved) = &self.saved {
                    cx.undo_as_administrator(saved, Edit::Saved);
                }
            }
            Edit::Saved(Ok(saved)) => {
                self.said = format!("Saved {}", saved.file().name());
                self.saved = Some(saved);
            }
            Edit::Saved(Err(why)) => self.said = cx.words(&why.reason()),
            Edit::Check => {
                cx.check_file(FileCheck::Sshd, "two", Edit::Checked);
            }
            Edit::Checked(Ok(mistakes)) => self.said = format!("{} mistakes", mistakes.len()),
            Edit::Checked(Err(why)) => self.said = cx.words(&why.reason()),
            Edit::Stop => cx.cancel("save"),
        }
    }
}

/// The editor of a file that holds "one" and is an administrator's to save.
fn editor() -> (TestApp, TestFile) {
    let folder = TestApp::new(App::new("org.example.files")).test_folder();
    let file = folder.file("sshd_config", "one").is_saved_by(FileSaving::AsAdministrator);
    let of = file_ref(file.path());
    (TestApp::showing(Editor { file: of, said: "Nothing".into(), saved: None }), file)
}

#[test]
fn a_file_is_saved_and_taken_back_once_an_administrator_says_yes() {
    let (mut app, file) = editor();
    let of = file_ref(file.path());
    assert_eq!(of.saving_blocking(), Ok(FileSaving::AsAdministrator));
    app.click(Role::Button, "Save");
    let question = AdministratorQuestion::Save(of, b"two".to_vec());
    assert_eq!(app.administrator_question(), Some(question));
    assert_eq!(file.bytes(), b"one", "nobody has said yes");
    app.answer_administrator(Ok(()));
    app.expect(Role::Label, "Saved sshd_config");
    assert_eq!(file.bytes(), b"two");
    app.click(Role::Button, "Undo");
    assert!(matches!(app.administrator_question(), Some(AdministratorQuestion::Undo(_))));
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one");
    app.click(Role::Button, "Undo");
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"two", "what was taken back is taken back");
}

#[test]
fn the_app_says_why_a_file_was_not_saved() {
    let (mut app, file) = editor();
    for (why, words) in [
        (NotSaved::Changed, "Another program changed the file, so it was not saved."),
        (NotSaved::NotAdministrator, "Only an administrator can change this file."),
        (NotSaved::Full, "The disk is full."),
        (
            NotSaved::Never(NeverSaved::OfSystem),
            "This file is part of the system, and only an update changes it.",
        ),
    ] {
        app.click(Role::Button, "Save");
        app.answer_administrator(Err(why));
        app.expect(Role::Label, words);
    }
    assert_eq!(file.bytes(), b"one");
}

#[test]
fn nobody_is_asked_for_a_client() {
    let (mut app, file) = editor();
    app.send_as(Edit::Save, Origin::client("Terminal"));
    app.settle();
    assert_eq!(app.administrator_question(), None);
    app.expect(Role::Label, "The app cannot change this file.");
    assert_eq!(file.bytes(), b"one");
}

#[test]
fn a_question_goes_when_the_app_no_longer_waits() {
    let (mut app, _file) = editor();
    app.click(Role::Button, "Save");
    assert!(app.administrator_question().is_some());
    app.click(Role::Button, "Stop");
    // What waited for the answer is dropped on a thread of the pool's.
    let until = Instant::now() + Duration::from_secs(10);
    while app.administrator_question().is_some() {
        assert!(Instant::now() < until, "the question stays");
    }
}

#[test]
fn a_check_says_what_is_wrong_and_asks_nobody() {
    let (mut app, _file) = editor();
    app.click(Role::Button, "Check");
    assert_eq!(app.administrator_question(), None);
    assert_eq!(app.check_question(), Some((FileCheck::Sshd, b"two".to_vec())));
    let mistake = FileMistake { line: Some(1), column: None, words: "no".into() };
    app.answer_check(Ok(vec![mistake]));
    app.expect(Role::Label, "1 mistakes");
    app.click(Role::Button, "Check");
    app.answer_check(Err(NotChecked::Failed));
    app.expect(Role::Label, "The text could not be checked.");
}
