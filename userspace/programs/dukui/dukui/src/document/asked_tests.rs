// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files of the system's: a program looks at them before they are saved, an
//! administrator is asked, and either can be answered with no.

use std::time::Duration;

use super::tests_letter::{all, button, press, says};
use super::{DocChange, Document, DocumentError, Loaded, SystemFile, doc_changes, doc_states};
use crate::access::Role;
use crate::testing::{AdministratorQuestion, Ending, TestApp, TestFile, file_ref};
use crate::{
    App, Attributes, Commands, Component, Cx, Doc, DocState, Element, FileCheck, FileKind,
    FileMistake, FileRef, FileSaving, IntoElement, NeverSaved, NotChecked, NotSaved, Origin,
    Subscriptions, Text, col, subscriptions, text,
};

/// Past the pause after which a change is written.
const PAUSE: Duration = Duration::from_secs(3);

/// Rules that a program reads from a file called `sshd.rules`. What the
/// person saves of them ends with a line break.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rules {
    words: String,
    name: String,
}

impl Document for Rules {
    fn reads() -> Vec<FileKind> {
        vec![FileKind::Text]
    }

    fn writes() -> Vec<FileKind> {
        vec![FileKind::Text]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Rules>, DocumentError> {
        let words = String::from_utf8_lossy(bytes).into_owned();
        let is_part = words.starts_with("part");
        let loaded = Loaded::new(Rules { words, ..Rules::default() });
        Ok(if is_part { loaded.only_to_read(Text::verbatim("That is a part.")) } else { loaded })
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        if self.words.contains("<no>") {
            let error = DocumentError::new(Text::verbatim("No such letter."));
            return Err(error.fix(Cmd::Put("yes".to_owned())).fix(Cmd::Save));
        }
        Ok(self.words.clone().into_bytes())
    }

    fn placed_in(&mut self, file: &FileRef) {
        self.name = file.name();
    }

    fn system_file(&self) -> Option<SystemFile> {
        (self.name == "sshd.rules").then(|| {
            SystemFile::new()
                .checked_by(FileCheck::Sshd)
                .then(Text::verbatim("Saved. Start it again."))
                .command("start again")
        })
    }

    fn finished(&self) -> Option<Rules> {
        let is_done = self.words.is_empty() || self.words.ends_with('\n');
        (!is_done).then(|| Rules { words: format!("{}\n", self.words), ..self.clone() })
    }

    fn begins_files() -> bool {
        true
    }

    fn has_lines() -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Say(String),
    Put(String),
    Told(DocChange),
    Stood,
    Save,
    Follow(bool),
    Reread(String),
    New(String),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Say(_) => "rules.say",
            Cmd::Put(_) => "rules.put",
            Cmd::Told(_) => "rules.told",
            Cmd::Stood => "rules.stood",
            Cmd::Save => "rules.save",
            Cmd::Follow(_) => "rules.follow",
            Cmd::Reread(_) => "rules.reread",
            Cmd::New(_) => "rules.new",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Save => "Save now",
            Cmd::Put(_) => "Put yes",
            _ => return None,
        }))
    }
}

struct Desk {
    rules: Doc<Rules>,
    told: Vec<DocChange>,
    stood: Vec<DocState>,
}

impl Component for Desk {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let mistakes = self.rules.mistakes().len();
        col![
            text(Text::data(&format!("told: {:?}", self.told))),
            text(Text::data(&format!("stood: {:?}", self.stood))),
            text(Text::data(&format!("{mistakes} mistakes, {:?}", self.rules.trouble()))),
        ]
        .into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Desk>) {
        match command {
            Cmd::Say(words) => {
                cx.undo(Cmd::Put(self.rules.get().words.clone()));
                self.rules.edit().words.push_str(&words);
            }
            Cmd::Put(words) => {
                let before = std::mem::replace(&mut self.rules.edit().words, words);
                cx.undo(Cmd::Put(before));
            }
            Cmd::Told(change) => self.told.push(change),
            Cmd::Stood => self.stood.push(self.rules.state()),
            Cmd::Save => self.rules.save(cx),
            Cmd::Follow(follows) => self.rules.reads_again(!follows, cx),
            Cmd::Reread(words) => {
                let is_part = words.starts_with("part");
                let read = Loaded::new(Rules { words, ..self.rules.get().clone() });
                let why = Text::verbatim("That is a part.");
                self.rules.reread(if is_part { read.only_to_read(why) } else { read }, cx);
            }
            Cmd::New(words) => cx.new_document_with(Rules { words, ..Rules::default() }),
        }
    }

    fn subscriptions(&self) -> Subscriptions<Cmd> {
        subscriptions![doc_changes(&self.rules, Cmd::Told), doc_states(&self.rules, Cmd::Stood)]
    }
}

fn app() -> App {
    App::new("org.example.rules").documents(|rules| Desk {
        rules,
        told: Vec::new(),
        stood: Vec::new(),
    })
}

fn say(app: &mut TestApp, words: &str) {
    app.run(Cmd::Say(words.to_owned()));
    app.settle();
}

/// The app with the file `name`, which is saved as `saving` says.
fn open(name: &str, holds: &str, saving: FileSaving) -> (TestApp, TestFile) {
    let mut app = TestApp::new(app());
    let file = app.test_folder().file(name, holds).is_saved_by(saving);
    app.open_files([&file]);
    app.settle();
    (app, file)
}

fn mistake(line: u32) -> FileMistake {
    FileMistake { line: Some(line), column: None, words: "no such rule".to_owned() }
}

#[test]
fn an_administrator_is_asked_only_as_the_person_saves_and_a_draft_has_it_until_then() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    says(&mut app, "Saving asks for an administrator.");
    say(&mut app, "two");
    app.advance(PAUSE);
    assert_eq!(app.administrator_question(), None, "nobody is asked by itself");
    assert_eq!(file.bytes(), b"one\n");

    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo", "the draft had it");
    press(&mut app, "Ctrl+S");
    let asked = AdministratorQuestion::Save(file_ref(file.path()), b"one\ntwo\n".to_vec());
    assert_eq!(app.administrator_question(), Some(asked), "what is finished is saved");
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one\ntwo\n");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    press(&mut app, "Ctrl+Z");
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo", "that can be undone");
}

#[test]
fn a_no_leaves_the_file_and_the_work_as_they_are() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    app.answer_administrator(Err(NotSaved::Canceled));
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    assert_eq!(file.bytes(), b"one\n");
    says(&mut app, "Saving asks for an administrator.");

    press(&mut app, "Ctrl+S");
    app.answer_administrator(Err(NotSaved::Busy));
    says(&mut app, "Try again later.");
    says(&mut app, "Your changes are kept on this computer.");
    press(&mut app, "Ctrl+S");
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one\ntwo\n");
    assert!(!all(&mut app).contains("Try again later."));
}

#[test]
fn undo_asks_an_administrator_again_and_then_the_document_is_as_before_too() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    app.answer_administrator(Ok(()));
    button(&mut app, "Undo…");
    assert!(matches!(app.administrator_question(), Some(AdministratorQuestion::Undo(_))));
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one\n");
    assert_eq!(app.window(0).document_bytes(), b"one\n");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    says(&mut app, "told: [Reverted]");
    assert!(!all(&mut app).contains("another program"), "nobody else changed it");
    // Taken back in turn, it is as it was saved.
    button(&mut app, "Undo…");
    app.answer_administrator(Ok(()));
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo\n");
}

#[test]
fn a_draft_has_the_work_while_an_administrator_is_asked() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    assert!(app.administrator_question().is_some());
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo\n");
    assert_eq!(file.bytes(), b"one\n");
}

#[test]
fn nobody_is_asked_for_a_client_whose_save_waited_for_the_persons() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    app.send_as(Cmd::Save, Origin::client("Terminal"));
    app.settle();
    app.answer_administrator(Ok(()));
    assert_eq!(app.administrator_question(), None);
    assert_eq!(file.bytes(), b"one\ntwo\n");
    // The person's own is asked about, whoever else wants it saved.
    say(&mut app, "three\n");
    press(&mut app, "Ctrl+S");
    say(&mut app, "four\n");
    press(&mut app, "Ctrl+S");
    app.send_as(Cmd::Save, Origin::client("Terminal"));
    app.settle();
    app.answer_administrator(Ok(()));
    assert!(app.administrator_question().is_some());
}

#[test]
fn what_is_written_while_undo_is_asked_about_stays() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    app.answer_administrator(Ok(()));
    button(&mut app, "Undo…");
    say(&mut app, "three\n");
    app.answer_administrator(Ok(()));
    app.settle();
    assert_eq!(file.bytes(), b"one\n");
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo\nthree\n");
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
}

#[test]
fn an_undo_that_could_not_be_asked_about_can_be_tried_once_more() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    app.answer_administrator(Ok(()));
    button(&mut app, "Undo…");
    app.answer_administrator(Err(NotSaved::Busy));
    button(&mut app, "Dismiss");
    button(&mut app, "Undo…");
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one\n");
}

#[test]
fn an_administrator_is_not_asked_about_a_file_that_changed_a_moment_ago() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    file.write("other\n");
    press(&mut app, "Ctrl+S");
    assert_eq!(app.administrator_question(), None);
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
    assert_eq!(file.bytes(), b"other\n");
}

#[test]
fn what_another_program_wrote_goes_only_once_the_person_and_the_administrator_say_so() {
    let (mut app, file) = open("hosts", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    file.write("other\n");
    app.settle();
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
    button(&mut app, "Keep mine");
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one\ntwo\n");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
}

#[test]
fn what_the_program_cannot_use_is_saved_only_if_the_person_says_so() {
    let (mut app, file) = open("sshd.rules", "one\n", FileSaving::Freely);
    say(&mut app, "two\n");
    app.advance(PAUSE);
    assert_eq!(file.bytes(), b"one\n", "it is not saved by itself");
    press(&mut app, "Ctrl+S");
    assert_eq!(app.check_question(), Some((FileCheck::Sshd, b"one\ntwo\n".to_vec())));
    app.answer_check(Ok(vec![mistake(2), mistake(3)]));
    app.find(Role::AlertDialog, "The SSH server would not start with this file");
    says(&mut app, "Line 2: “no such rule” And 1 more line.");
    button(&mut app, "Go to the line");
    says(&mut app, "told: [Checked, ToLine(2)]");
    says(&mut app, "2 mistakes, None");
    assert_eq!(app.window(0).doc_state(), DocState::Edited);

    press(&mut app, "Ctrl+S");
    app.answer_check(Ok(vec![mistake(2)]));
    assert_eq!(file.bytes(), b"one\n");
    button(&mut app, "Save anyway…");
    assert_eq!(app.check_question(), None, "it is not asked a second time");
    assert_eq!(file.bytes(), b"one\ntwo\n");
    says(&mut app, "Saved. Start it again.");
    button(&mut app, "Copy the command");
    assert_eq!(
        app.clipboard().and_then(|held| held.as_text().map(str::to_owned)).as_deref(),
        Some("start again")
    );
    button(&mut app, "Dismiss");
    assert!(!all(&mut app).contains("Start it again."));
}

#[test]
fn what_is_written_while_the_program_looks_is_not_saved_unlooked_at() {
    let (mut app, file) = open("sshd.rules", "one\n", FileSaving::Freely);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    say(&mut app, "three\n");
    app.answer_check(Ok(vec![mistake(2)]));
    button(&mut app, "Save anyway…");
    assert_eq!(file.bytes(), b"one\n");
    assert_eq!(app.check_question(), Some((FileCheck::Sshd, b"one\ntwo\nthree\n".to_vec())));
    app.answer_check(Ok(Vec::new()));
    assert_eq!(file.bytes(), b"one\ntwo\nthree\n");
}

#[test]
fn a_document_that_could_not_be_checked_is_not_saved_until_the_person_says_so() {
    let (mut app, file) = open("sshd.rules", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+S");
    app.answer_check(Err(NotChecked::Busy));
    says(&mut app, "could not be checked by the program that reads it");
    button(&mut app, "Back");
    assert_eq!(app.administrator_question(), None);
    press(&mut app, "Ctrl+S");
    app.answer_check(Ok(Vec::new()));
    app.answer_administrator(Ok(()));
    assert_eq!(file.bytes(), b"one\ntwo\n");
}

#[test]
fn a_document_that_cannot_be_written_asks_nobody() {
    let (mut app, _file) = open("sshd.rules", "one\n", FileSaving::AsAdministrator);
    say(&mut app, "<no>");
    press(&mut app, "Ctrl+S");
    assert_eq!(app.check_question(), None);
    // What no file can hold, a draft cannot either.
    says(&mut app, "No such letter. Your changes are kept in memory.");
    app.find(Role::Button, "Save now");
    button(&mut app, "Put yes");
    assert_eq!(app.window(0).document_bytes(), b"yes");
}

#[test]
fn closing_saves_by_way_of_the_program_and_stays_for_its_question() {
    let (mut app, file) = open("sshd.rules", "one\n", FileSaving::Freely);
    say(&mut app, "two\n");
    press(&mut app, "Ctrl+W");
    button(&mut app, "Save");
    app.answer_check(Ok(vec![mistake(1)]));
    assert_eq!(app.windows(), 1);
    button(&mut app, "Go to the line");
    press(&mut app, "Ctrl+W");
    button(&mut app, "Save");
    app.answer_check(Ok(Vec::new()));
    app.settle();
    assert_eq!(app.windows(), 0);
    assert_eq!(file.bytes(), b"one\ntwo\n");
}

#[test]
fn a_file_that_nobody_saves_says_why_and_is_saved_as_another() {
    let (mut app, _file) = open("bin", "one\n", FileSaving::Never(NeverSaved::OfSystem));
    says(&mut app, "only an update changes it");
    press(&mut app, "Ctrl+S");
    assert_eq!(app.administrator_question(), None);
    app.cancel_file_chooser();
    drop(app);
    let (mut app, _file) = open("log", "part\n", FileSaving::Freely);
    says(&mut app, "That is a part.");
}

#[test]
fn a_line_that_another_program_leads_to_is_told_to_the_window_open_or_not() {
    let mut app = TestApp::new(app());
    let file = app.test_folder().file("notes", "one\ntwo\n");
    app.open_file_at(&file, 2);
    app.settle();
    says(&mut app, "told: [ToLine(2)]");
    app.open_file_at(&file, 1);
    app.settle();
    assert_eq!(app.windows(), 1);
    says(&mut app, "told: [ToLine(2), ToLine(1)]");
}

#[test]
fn a_file_that_is_followed_is_read_again_only_once_that_ends() {
    let (mut app, file) = open("log", "one\n", FileSaving::Freely);
    app.run(Cmd::Follow(true));
    file.write("one\ntwo\n");
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"one\n");
    app.run(Cmd::Follow(false));
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo\n");
    assert!(!all(&mut app).contains("another program"), "the app asked for it");
}

#[test]
fn what_the_file_holds_can_be_read_in_another_way_without_a_change_to_save() {
    let (mut app, _file) = open("notes", "one\n", FileSaving::Freely);
    app.run(Cmd::Reread("eins\n".to_owned()));
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"eins\n");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    says(&mut app, "told: [Reread]");
}

#[test]
fn a_file_that_was_read_as_a_part_of_it_is_left_alone_until_that_is_undone() {
    let (mut app, file) = open("notes", "one\n", FileSaving::Freely);
    app.run(Cmd::Reread("part".to_owned()));
    app.settle();
    says(&mut app, "That is a part.");
    say(&mut app, "x");
    app.advance(PAUSE);
    assert_eq!(file.bytes(), b"one\n");
    press(&mut app, "Ctrl+Z");
    press(&mut app, "Ctrl+Z");
    assert_eq!(app.window(0).document_bytes(), b"one\n");
    assert!(!all(&mut app).contains("That is a part."));
    press(&mut app, "Ctrl+Shift+Z");
    says(&mut app, "That is a part.");
}

#[test]
fn what_a_log_has_by_now_is_nothing_to_undo() {
    let (mut app, file) = open("log", "one\n", FileSaving::Freely);
    app.run(Cmd::Follow(true));
    app.settle();
    file.write("one\ntwo\n");
    app.run(Cmd::Reread("one\ntwo\n".to_owned()));
    app.settle();
    press(&mut app, "Ctrl+Z");
    assert_eq!(app.window(0).document_bytes(), b"one\ntwo\n");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
}

#[test]
fn a_file_that_is_not_there_is_begun_and_made_as_it_is_saved() {
    let mut app = TestApp::new(app());
    let file = app.test_folder().file("plan", "");
    file.remove();
    app.open_files([&file]);
    app.settle();
    assert_eq!(app.window(0).title(), "plan");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    say(&mut app, "First");
    press(&mut app, "Ctrl+S");
    assert_eq!(file.bytes(), b"First\n");
}

#[test]
fn a_window_opens_with_a_new_document_that_the_app_made() {
    let mut app = TestApp::new(app());
    app.run(Cmd::New("made".to_owned()));
    app.settle();
    assert_eq!(app.windows(), 2);
    assert_eq!(app.window(1).document_bytes(), b"made");
    assert!(app.window(1).is_edited());
}

#[test]
fn a_window_hears_how_a_save_goes() {
    let (mut app, file) = open("notes", "one\n", FileSaving::Freely);
    say(&mut app, "two\n");
    app.run(Cmd::Save);
    app.settle();
    assert_eq!(file.bytes(), b"one\ntwo\n");
    says(&mut app, "Saving, Saved");
}
