// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kind of a file, and what is remembered of it and of its kind.

use super::*;

#[test]
fn the_foot_says_how_the_file_is_written() {
    let (mut app, _folder, _file) = editor_of("web.toml", "a = [\r\n  1,\r\n]\r\n");
    app.expect(Role::PopupButton, "TOML");
    app.expect(Role::PopupButton, "UTF-8");
    app.expect(Role::PopupButton, "CRLF");
    app.expect(Role::PopupButton, "2 spaces");
}

#[test]
fn the_kind_that_the_person_says_is_kept_for_the_file() {
    let (mut app, _folder, file) = editor_of("notes", "a = 1\n");
    app.expect(Role::PopupButton, "Plain text");
    app.click(Role::PopupButton, "Plain text");
    app.click(Role::RadioMenuItem, "TOML");
    app.expect(Role::PopupButton, "TOML");
    let mut app = app.restarted(Ending::Quit, crate::app());
    open(&mut app, &file);
    app.expect(Role::PopupButton, "TOML");
}

#[test]
fn line_numbers_and_wrap_are_kept_for_every_file_of_the_kind() {
    let (mut app, folder, _) = editor_of("web.toml", "port = 1\n");
    app.run(EditorCommand::Numbers(false));
    app.run(EditorCommand::Wrap(true));
    open(&mut app, &folder.file("other.toml", "port = 2\n"));
    let kept = app.stored::<Kept>();
    assert!(!kept.numbers(Kind::Toml, false) && kept.wrap(Kind::Toml));
    assert!(kept.numbers(Kind::Json, false) && !kept.wrap(Kind::Json));
}
