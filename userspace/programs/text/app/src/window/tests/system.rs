// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file of the system's (drawing 02), on a system that plays what an
//! administrator and the SSH server say.

use std::sync::Arc;

use dukui::clipboard::ClipboardData;
use dukui::testing::AdministratorQuestion;
use dukui::{FileCheck, FileMistake, FileSaving, NeverSaved, NotChecked, NotSaved};
use text_checks::Known;

use super::*;

/// A computer that knows `sshd_config`, wherever it is.
pub(super) fn ssh() -> System {
    let table = "[[file]]\npath = \"sshd_config\"\nkind = \"text\"\ncheck = \"sshd\"\n\
                 manual = \"sshd_config(5)\"\nafter = \"sshd\"\n";
    System {
        free_memory: || Some(2_100_000_000),
        reached: |_| false,
        files: Some(Arc::new(Known::from_toml(table).unwrap())),
    }
}

pub(super) const CONFIG: &str = "# How this computer is reached\nPort 22\nPermitRootLogin no\n\
                      PasswordAuthentication no\nAllowUsers alex dana\n";

/// The editor with that file, which is saved as `saving` says.
pub(super) fn sshd_config(saving: FileSaving) -> (TestApp, TestFolder, TestFile) {
    let mut app = editor_on(ssh());
    let folder = app.test_folder();
    let file = folder.file("sshd_config", CONFIG).is_saved_by(saving);
    open(&mut app, &file);
    (app, folder, file)
}

/// What `sshd -t` says of a file with `nope` in its fourth line.
pub(super) fn nope() -> Vec<FileMistake> {
    let words = "Bad yes/no argument: nope".to_owned();
    vec![FileMistake { line: Some(4), column: None, words }]
}

/// Has the text saved, of which the SSH server says `said`.
pub(super) fn save_checked(app: &mut TestApp, said: Result<Vec<FileMistake>, NotChecked>) {
    app.press("Ctrl+S");
    wait_for(app, "it is checked", |app| app.check_question().is_some());
    assert_eq!(app.check_question().unwrap().0, FileCheck::Sshd);
    app.answer_check(said);
    app.settle();
}

/// Answers the system's question.
pub(super) fn answer(app: &mut TestApp, answer: Result<(), NotSaved>) {
    app.answer_administrator(answer);
    is_saved(app);
}

fn line(file: &TestFile, at: usize) -> String {
    String::from_utf8(file.bytes()).unwrap().lines().nth(at).unwrap_or_default().to_owned()
}

/// Has the fourth line end in `nope`.
fn type_nope(app: &mut TestApp) {
    app.press("Ctrl+Home");
    for _ in 0..3 {
        app.press("Down");
    }
    app.press("End");
    app.press("Ctrl+Backspace");
    app.type_text("nope");
}

#[test]
fn a_file_of_the_systems_is_saved_by_an_administrator_and_says_what_is_still_to_do() {
    let (mut app, _folder, file) = sshd_config(FileSaving::AsAdministrator);
    let whose = "This file belongs to the system. Saving asks for an administrator.";
    app.expect(Role::Status, whose);
    app.expect(Role::PopupButton, "Plain text: SSH server");
    type_at_end(&mut app, "# more\n");
    save_checked(&mut app, Ok(vec![]));
    let Some(AdministratorQuestion::Save(asked, bytes)) = app.administrator_question() else {
        panic!("an administrator is asked")
    };
    assert_eq!(asked.name(), "sshd_config");
    assert!(bytes.ends_with(b"# more\n"));
    assert_eq!(file.bytes(), CONFIG.as_bytes());
    app.expect(Role::Label, "Saving…");
    answer(&mut app, Ok(()));
    assert_eq!(line(&file, 5), "# more");
    app.expect(Role::Status, "Saved. sshd uses it once it is reloaded.");
    app.click(Role::Button, "Copy the command");
    let copied = app.clipboard().unwrap();
    assert_eq!(copied, ClipboardData::text("elevate service sshd reload"));
}

#[test]
fn undo_asks_an_administrator_again_and_then_the_text_is_as_before_too() {
    let (mut app, _folder, file) = sshd_config(FileSaving::AsAdministrator);
    type_at_end(&mut app, "# more\n");
    save_checked(&mut app, Ok(vec![]));
    answer(&mut app, Ok(()));

    app.click(Role::Button, "Undo…");
    assert!(matches!(app.administrator_question(), Some(AdministratorQuestion::Undo(_))));
    answer(&mut app, Err(NotSaved::Canceled));
    assert!(text(&mut app).ends_with("# more\n"));
    app.click(Role::Button, "Undo…");
    answer(&mut app, Ok(()));
    assert_eq!(file.bytes(), CONFIG.as_bytes());
    assert_eq!(text(&mut app), CONFIG);
    wait_for(&mut app, "it is as the file is", |app| app.has(Role::Label, "Saved"));
}

#[test]
fn what_the_program_would_not_start_with_is_not_saved_until_the_person_says_so() {
    let (mut app, _folder, file) = sshd_config(FileSaving::AsAdministrator);
    type_nope(&mut app);
    save_checked(&mut app, Ok(nope()));
    assert!(app.administrator_question().is_none());
    app.expect(Role::Label, "Line 4: “Bad yes/no argument: nope”");
    app.click(Role::Button, "Go to the line");
    app.expect_none(Role::Button, "Save anyway…");
    assert_eq!(app.find(Role::Button, "List of what is wrong").value(), "1 mistake");
    save_checked(&mut app, Ok(nope()));
    app.click(Role::Button, "Save anyway…");
    answer(&mut app, Ok(()));
    assert_eq!(line(&file, 3), "PasswordAuthentication nope");
}

#[test]
fn a_text_that_could_not_be_checked_is_saved_only_when_the_person_says_so() {
    let (mut app, _folder, file) = sshd_config(FileSaving::AsAdministrator);
    type_at_end(&mut app, "# more\n");
    save_checked(&mut app, Err(NotChecked::Failed));
    assert!(app.administrator_question().is_none());
    app.expect(
        Role::AlertDialog,
        "“sshd_config” could not be checked by the program that reads it",
    );
    app.click(Role::Button, "Save anyway…");
    answer(&mut app, Ok(()));
    assert_eq!(line(&file, 5), "# more");
}

#[test]
fn nothing_is_saved_when_an_administrator_says_no() {
    let (mut app, _folder, file) = sshd_config(FileSaving::AsAdministrator);
    type_at_end(&mut app, "# more\n");
    save_checked(&mut app, Ok(vec![]));
    answer(&mut app, Err(NotSaved::Canceled));
    assert_eq!(file.bytes(), CONFIG.as_bytes());
    assert!(app.window(0).is_edited());
    app.expect(Role::Status, "This file belongs to the system. Saving asks for an administrator.");
}

#[test]
fn a_file_that_changed_meanwhile_is_not_saved_over_unasked() {
    let (mut app, _folder, _file) = sshd_config(FileSaving::AsAdministrator);
    type_at_end(&mut app, "# more\n");
    save_checked(&mut app, Ok(vec![]));
    answer(&mut app, Err(NotSaved::Changed));
    app.expect(Role::Button, "Keep mine");
}

#[test]
fn a_file_that_the_person_may_not_change_is_for_reading_and_says_why() {
    let (mut app, _folder, _file) = sshd_config(FileSaving::NotAdministrator);
    app.find_containing(Role::Status, "Only an administrator can change this file.");
    app.expect(Role::Label, "Only for reading");
    type_at_end(&mut app, "x");
    assert!(!app.window(0).is_edited());
    drop(app);

    let (mut app, _folder, _file) = sshd_config(FileSaving::Never(NeverSaved::OfSystem));
    app.expect(Role::Label, "Only for reading");
    app.find_containing(Role::Status, "only an update changes it");
}
