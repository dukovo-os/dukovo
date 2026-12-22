// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `password_field`: the dots it shows the reader and the eye, the secret
//! it sends, and what it never lets out: a copy, a primary selection, the
//! text in a `Debug`.

use std::borrow::Cow;

use dukui_platform::{ContentPurpose, Key, Named};

use super::super::line::on_one_line_event;
use super::{Command, account, node, ran, said};
use crate::Secret;
use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::testing::TestApp;
use crate::widget::Event;

fn typed(app: &mut TestApp, text: &str) {
    app.click(Role::PasswordField, "Password");
    app.type_text(text);
}

fn last_sent() -> Secret {
    match ran().pop() {
        Some(Command::SetPassword(secret)) => secret,
        other => panic!("the last command was {other:?}, not a password"),
    }
}

#[test]
fn typing_sends_the_secret_and_shows_a_dot_for_each_character() {
    let mut app = account();
    typed(&mut app, "hunter2");
    assert_eq!(last_sent().expose_secret(), "hunter2");
    let read = node(&mut app, Role::PasswordField, "Password");
    assert_eq!(read.lines, ["•••••••"]);
    assert_eq!(read.value, "•••••••");
}

#[test]
fn the_keys_edit_the_secret_by_character_and_word() {
    let mut app = account();
    typed(&mut app, "pass word");
    app.press("Backspace");
    app.press("Ctrl+Left");
    app.press("Delete");
    assert_eq!(last_sent().expose_secret(), "ass wor");
}

#[test]
fn a_composition_and_a_dead_key_reach_the_secret() {
    let mut app = account();
    typed(&mut app, "a");
    app.compose("に");
    assert_eq!(node(&mut app, Role::PasswordField, "Password").lines, ["••"]);
    app.commit("日");
    assert_eq!(last_sent().expose_secret(), "a日");
    app.press_key(&Key::Other(0xfe51), 40);
    app.type_text("e");
    assert_eq!(last_sent().expose_secret(), "a日é");
}

#[test]
fn pasting_goes_in_as_one_line() {
    let mut app = account();
    typed(&mut app, "");
    app.set_clipboard(&ClipboardData::text("two\nlines"));
    app.paste();
    assert_eq!(last_sent().expose_secret(), "two lines");
}

#[test]
fn a_paste_cut_short_that_begins_with_a_mark_says_so_under_the_field() {
    let mut app = account();
    typed(&mut app, "e");
    let tall =
        |app: &mut TestApp| app.find(Role::PasswordField, "Password").place().expect("it shows")[3];
    let plain = tall(&mut app);
    // The mark joins the letter before it, so the dots are counted anew.
    app.set_clipboard(&ClipboardData::text(format!("\u{301}{}", "b".repeat(100_000))));
    app.paste();
    app.settle();
    assert!(last_sent().expose_secret().starts_with("e\u{301}b"));
    assert!(tall(&mut app) > plain, "nothing says that a part was left out");
}

#[test]
fn copying_and_cutting_never_reach_the_clipboard() {
    let mut app = account();
    typed(&mut app, "hunter2");
    app.set_clipboard(&ClipboardData::text("kept"));
    app.press("Ctrl+a");
    app.press("Ctrl+c");
    assert_eq!(
        app.clipboard().and_then(|data| data.as_text().map(str::to_owned)).as_deref(),
        Some("kept")
    );
    app.press("Ctrl+x");
    assert_eq!(
        app.clipboard().and_then(|data| data.as_text().map(str::to_owned)).as_deref(),
        Some("kept")
    );
    assert_eq!(said(&mut app).last().map(String::as_str), Some("A password is never copied."));
    assert_eq!(last_sent().expose_secret(), "hunter2");
}

#[test]
fn a_selection_is_never_offered_as_the_primary_selection() {
    let mut app = account();
    app.set_middle_click_paste(true);
    typed(&mut app, "hunter2");
    app.press("Ctrl+a");
    assert_eq!(app.primary_selection(), None);
}

#[test]
fn the_secret_is_in_no_debug_output() {
    let secret = Secret::new("hunter2".to_owned());
    assert!(!format!("{secret:?}").contains("hunter2"));
    assert!(!format!("{:?}", Command::SetPassword(secret)).contains("hunter2"));
}

#[test]
fn the_input_method_is_told_it_is_a_password() {
    let mut app = account();
    typed(&mut app, "");
    let told = app.told_text_input().expect("the field has the focus");
    assert_eq!(told.purpose, ContentPurpose::Password);
    assert!(told.hints.hidden_text);
    assert!(told.hints.sensitive_data);
    assert!(!told.hints.completion);
}

#[test]
fn the_input_method_is_told_none_of_the_text_and_deletes_by_the_dots() {
    let mut app = account();
    typed(&mut app, "hunter2");
    let told = app.told_text_input().expect("the field has the focus");
    assert_eq!((told.surrounding.as_str(), told.cursor), ("", 0..0));
    // An input method that knows no text takes a byte for a character.
    app.delete_around(1, 0);
    assert_eq!(last_sent().expose_secret(), "hunter");
}

#[test]
fn the_reader_is_told_the_field_is_protected_and_gets_no_text() {
    let mut app = account();
    typed(&mut app, "hunter2");
    let read = node(&mut app, Role::PasswordField, "Password");
    assert!(read.lines.iter().all(|line| !line.contains("hunter2")));
    assert!(!read.value.contains("hunter2"));
}

#[test]
fn caps_lock_is_noted_once_when_it_goes_on() {
    let mut app = account();
    typed(&mut app, "x");
    app.press_key(&Key::Named(Named::CapsLock), 58);
    assert_eq!(said(&mut app), ["Caps Lock is on."]);
    app.type_text("y");
    assert_eq!(said(&mut app), ["Caps Lock is on."]);
}

#[test]
fn typing_is_undone_as_a_step_named_for_the_command() {
    let mut app = account();
    typed(&mut app, "abc");
    app.click(Role::TextField, "Name");
    app.click(Role::PasswordField, "Password");
    app.type_text("d");
    assert_eq!(app.undo_label(), "Undo Password");
    app.press("Ctrl+z");
    assert_eq!(last_sent().expose_secret(), "abc");
    app.press("Ctrl+z");
    assert_eq!(last_sent().expose_secret(), "");
}

#[test]
fn a_paste_with_a_windows_line_break_is_one_space_in_the_secret() {
    let mut app = account();
    typed(&mut app, "");
    app.set_clipboard(&ClipboardData::text("a\r\nb"));
    app.paste();
    assert_eq!(last_sent().expose_secret(), "a b");
    assert_eq!(node(&mut app, Role::PasswordField, "Password").lines, ["•••"]);
}

#[test]
fn a_mark_typed_mid_password_joins_its_letter_and_typing_goes_on_after_it() {
    let mut app = account();
    typed(&mut app, "abcd");
    app.press("Home");
    app.press("Right");
    app.press("Right");
    app.type_text("\u{301}");
    assert_eq!(node(&mut app, Role::PasswordField, "Password").lines, ["••••"]);
    app.type_text("x");
    assert_eq!(last_sent().expose_secret(), "ab\u{301}xcd");
}

#[test]
fn a_composition_whose_cursor_is_outside_its_text_is_shown_as_dots() {
    use crate::element::IntoElement;
    use crate::layout::Size;
    use crate::widget::Event;
    use crate::window_tree::WindowTree;
    use crate::window_tree::env::Env;
    use dukui_text::edit::Composition;

    let empty = Secret::new(String::new());
    let view: crate::Element<Command> =
        crate::col![crate::password_field(&empty, Command::SetPassword)].into_element();
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    for cursor in [0..9, 1..2] {
        let composition = Composition { text: "日本".to_owned(), cursor: Some(cursor) };
        window.deliver(&[vec![0]], &Event::Compose(composition));
    }
    let field = window.access_nodes().into_iter().next().expect("the field has a node").node;
    let shown: String = field.text_runs().iter().map(|run| run.text.as_str()).collect();
    assert_eq!(shown, "••");
}

#[test]
fn a_password_with_no_line_break_is_not_copied_on_its_way_in() {
    let pasted = Event::Pasted("correct horse".to_owned());
    assert!(matches!(on_one_line_event(&pasted), Cow::Borrowed(_)));
    let broken = Event::Pasted("correct\nhorse".to_owned());
    assert_eq!(*on_one_line_event(&broken), Event::Pasted("correct horse".to_owned()));
}
