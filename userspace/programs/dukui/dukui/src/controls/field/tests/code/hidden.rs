// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The characters that do not show, as the person and the reader meet them.

use super::{Source, point, said, text};
use crate::access::Role;
use crate::testing::Variants;

/// A line whose letters would show in another order than the program reads
/// them in, one with a letter of no width, and one with spaces of two kinds.
const CODE: &str =
    "if admin { /*\u{202e} } \u{2066}begin*/\nlet us\u{200b}er = 1;\n\tlet\u{a0}b  = 2;\n";

#[test]
fn a_mark_says_the_name_and_the_text_keeps_the_character() {
    let mut app = Source::new(CODE).shown();
    point(&mut app, 1, 6, 6.0);
    app.advance(std::time::Duration::from_secs(1));
    app.expect(Role::Label, "Zero-width space, U+200B");
    // `value` gives a space for every kind of space.
    assert_eq!(text(&mut app), CODE.replace('\u{a0}', " "));
}

#[test]
fn the_cursor_that_comes_to_one_says_its_name() {
    let mut app = Source::new("a\u{202e}b").shown();
    let before = app.announcements().len();
    app.press("Right");
    let name = "Sign that turns the order of the letters around, U+202E";
    assert!(said(&mut app, before).contains(&name.to_owned()));
    app.press("Delete");
    assert_eq!(text(&mut app), "ab");
}

fn picture(name: &str, spaces: bool) {
    let mut app = if spaces {
        Source::new(CODE).dressed(|_, editor| editor.show_spaces(true)).shown()
    } else {
        Source::new(CODE).shown()
    };
    app.resize(320, 90);
    app.settle();
    app.snapshot_in(name, Variants::ALL);
}

#[test]
fn golden_characters_that_do_not_show() {
    picture("code-hidden", false);
}

#[test]
fn golden_spaces_and_tabs_shown() {
    picture("code-spaces", true);
}
