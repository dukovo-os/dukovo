// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of texts that read from the right, and of both ways in one text.

use super::choosing::{copied, double_click, place};
use super::{app, node};
use crate::access::Role;
use crate::testing::TestApp;

const HELLO: &str = "مرحبا بكم في دوكوفو.";

/// `app` in a language that reads from the right.
fn from_the_right(markdown: &str) -> TestApp {
    let mut app = app(markdown);
    app.set_languages(&["ar"], "ar");
    app
}

/// The words at the left edge of the text, `down` from its top, and those
/// at its right edge.
fn at_the_edges(app: &mut TestApp, down: f64) -> [String; 2] {
    let [left, top, wide, _] = place(app, Role::Document, "Help");
    [left + 24.0, left + wide - 24.0].map(|x| {
        double_click(app, (x, top + down));
        app.press("Ctrl+C");
        let words = app.clipboard().and_then(|it| it.as_text().map(str::to_owned));
        app.set_clipboard(&crate::clipboard::ClipboardData::text(""));
        words.unwrap_or_default()
    })
}

#[test]
fn each_paragraph_begins_at_the_side_that_its_first_letter_reads_from() {
    let text = format!("Dukovo greets.\n\n{HELLO}");
    for language in ["en-US", "ar"] {
        let mut app = app(&text);
        app.set_languages(&[language], language);
        app.resize(500, 400);
        let [first, _] = at_the_edges(&mut app, 10.0);
        assert_eq!(first, "Dukovo");
        let [_, last] = at_the_edges(&mut app, 41.0);
        assert_eq!(last, "مرحبا");
    }
}

#[test]
fn a_table_reads_the_way_of_its_words() {
    let x =
        |app: &mut TestApp, name: &str| node(app, Role::ColumnHeader, name).at.expect("shows")[0];
    {
        let mut english = from_the_right("| Key | Does |\n|---|---|\n| F2 | Renames |");
        assert!(x(&mut english, "Key") < x(&mut english, "Does"));
    }
    let mut arabic = app("| مفتاح | عمل |\n|---|---|\n| F2 | Renames |");
    assert!(x(&mut arabic, "مفتاح") > x(&mut arabic, "عمل"));
}

#[test]
fn code_in_a_text_from_the_right_keeps_its_button_beside_its_lines_ends() {
    let mut app = from_the_right(&format!("{HELLO}\n\n```sh\nlp\n```"));
    let button = place(&mut app, Role::Button, "Copy the code");
    let page = place(&mut app, Role::Document, "Help");
    assert!(button[0] > page[0] + page[2] / 2.0);
}

#[test]
fn a_text_from_the_right_is_copied_as_it_is_written() {
    let markdown = format!("{HELLO}\n\n- {HELLO}\n");
    let mut app = from_the_right(&markdown);
    app.press("Ctrl+A");
    assert_eq!(copied(&mut app).1, markdown);
}
