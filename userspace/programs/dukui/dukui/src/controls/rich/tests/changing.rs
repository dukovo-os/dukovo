// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of a text that changes while a person reads it.

use super::choosing::copied;
use super::in_view::{long, top};
use super::{Help, app, lines};
use crate::testing::TestApp;

/// Chooses the first four letters of the text.
fn choose_four(app: &mut TestApp) {
    app.press("Tab");
    app.press("Ctrl+Shift+Home");
    for _ in 0..4 {
        app.press("Shift+Right");
    }
}

#[test]
fn what_is_chosen_stays_chosen_while_an_answer_grows() {
    let mut app = app("Take the");
    choose_four(&mut app);
    for more in ["Take the first road", "Take the first road\n\n- to the left"] {
        app.run(Help::Say(more.into()));
        assert_eq!(copied(&mut app).0, "Take");
    }
}

#[test]
fn words_that_changed_are_chosen_no_more() {
    let mut app = app("Take the first road\n\nThen the second");
    choose_four(&mut app);
    app.run(Help::Say("Walk the first road\n\nThen the second".into()));
    app.set_clipboard(&crate::clipboard::ClipboardData::text("before"));
    app.press("Ctrl+C");
    assert_eq!(
        app.clipboard().and_then(|it| it.as_text().map(str::to_owned)),
        Some("before".into())
    );
}

#[test]
fn what_is_read_stays_in_view_when_the_text_above_it_changes() {
    let text = long(300);
    let mut app = app(&text);
    app.run(Help::Pick("part-20".into()));
    assert!(top(&mut app, 200).is_some());
    app.run(Help::Say(format!("One more\n\nand another\n\n{text}")));
    assert_eq!(lines(&mut app)[0], "Part 20");
}

#[test]
fn a_change_takes_nobody_back_to_what_they_found() {
    let text = long(300);
    let mut app = app(&text);
    app.run(Help::Look("Paragraph 7".into()));
    app.run(Help::Next);
    assert!(lines(&mut app).iter().any(|line| line.starts_with("Paragraph 70")));
    app.press("Tab");
    app.press("End");
    let last = lines(&mut app);
    // The place that the person is at is the same one of them, then not.
    app.run(Help::Say(format!("One more\n\n{text}")));
    assert_eq!(lines(&mut app), last);
    app.run(Help::Next);
    assert!(lines(&mut app).iter().any(|line| line.starts_with("Paragraph 71")));
    // In another text, they are to see where the words are.
    let other = long(300).replace("and more", "or less").replace("Part", "Page");
    app.run(Help::Say(other));
    assert!(lines(&mut app).iter().any(|line| line.starts_with("Paragraph 71")));
}

#[test]
fn another_text_is_read_from_its_start() {
    let mut app = app(&long(300));
    app.press("End");
    let other = long(300).replace("Paragraph", "Sentence").replace("Part", "Page");
    app.run(Help::Say(other));
    assert_eq!(lines(&mut app)[0], "Page 0");
}
