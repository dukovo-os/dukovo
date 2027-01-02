// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Choosing words, copying them, and following links.

use super::{Help, app, ran};
use crate::access::Role;
use crate::layout::Vector;
use crate::testing::TestApp;

/// What copying put on the clipboard: plain and as Markdown.
pub(super) fn copied(app: &mut TestApp) -> (String, String) {
    app.press("Ctrl+C");
    let data = app.clipboard().expect("something was copied");
    assert!(data.as_rich().is_some());
    let words = |words: Option<&str>| words.unwrap_or_default().to_owned();
    (words(data.as_text()), words(data.as_markdown()))
}

/// The place of the reader's node of `role` with the name `name`.
pub(super) fn place(app: &mut TestApp, role: Role, name: &str) -> [f64; 4] {
    app.find(role, name).place().expect("it is on the screen").map(f64::from)
}

pub(super) fn press_at(app: &mut TestApp, at: (f64, f64)) {
    app.press_at(at);
    app.release_at(at);
}

/// The pages of Help that links opened since this was last called.
pub(super) fn opened() -> Vec<String> {
    let page = |command| match command {
        Help::Open(page) => Some(page),
        _ => None,
    };
    ran().into_iter().filter_map(page).collect()
}

/// Chooses the word at `at`.
pub(super) fn double_click(app: &mut TestApp, at: (f64, f64)) {
    // Long enough after the last that it is no third press.
    app.advance(std::time::Duration::from_secs(2));
    press_at(app, at);
    press_at(app, at);
}

#[test]
fn everything_is_copied_plain_and_as_markdown() {
    let mut app = app("# Trip\n\nPack *warm*:\n\n1. socks\n2. hat");
    app.press("Ctrl+A");
    let (plain, markdown) = copied(&mut app);
    assert_eq!(plain, "Trip\n\nPack warm:\n\n1. socks\n2. hat");
    assert_eq!(markdown, "# Trip\n\nPack *warm*:\n\n1. socks\n2. hat\n");
}

#[test]
fn all_of_a_text_is_copied_though_little_of_it_was_ever_in_view() {
    let markdown = super::in_view::long(3_000);
    let mut app = app(&markdown);
    app.press("Ctrl+A");
    let (plain, copied) = copied(&mut app);
    assert_eq!(copied, crate::rich::RichText::from_markdown(&markdown).to_markdown());
    assert!(plain.contains("Paragraph 2999"));
}

#[test]
fn what_is_chosen_goes_on_to_blocks_of_every_kind_out_of_view() {
    let kinds = "- item\n\n> quote\n\n```sh\ncode\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n![A lake](lake.png)\n\n";
    let mut app = app(&format!("First words\n\n{}{kinds}Last words", super::in_view::long(200)));
    press_at(&mut app, (1.0, 1.0));
    app.press("Shift+Ctrl+Right");
    app.press("Shift+Ctrl+End");
    app.press("Shift+Ctrl+Left");
    let (plain, markdown) = copied(&mut app);
    assert!(plain.starts_with("First words"), "{plain:.40}");
    assert!(plain.ends_with("Last"), "{}", &plain[plain.len() - 40..]);
    assert!(plain.contains("a\tb\n1\t2"));
    assert!(markdown.contains("```sh\ncode\n```") && markdown.contains("![A lake](lake.png)"));
}

#[test]
fn a_part_of_one_block_is_copied_as_words() {
    let mut app = app("- one **two** three");
    let [left, top, ..] = place(&mut app, Role::Document, "Help");
    press_at(&mut app, (left + 60.0, top + 10.0));
    press_at(&mut app, (left + 60.0, top + 10.0));
    let (plain, markdown) = copied(&mut app);
    assert_eq!((&*plain, &*markdown), ("two", "**two**\n"));
}

/// Drags from the start of the words `from` to that of the words `to`, two
/// cells of a table.
fn drag(app: &mut TestApp, from: &str, to: &str) {
    let mut start = |role: Role, name: &str| {
        let [left, top, _, tall] = place(app, role, name);
        (left + 0.5, top + tall / 2.0)
    };
    let (from, to) = (start(Role::Cell, from), start(Role::Cell, to));
    // Long enough after the last that it is no second press.
    app.advance(std::time::Duration::from_secs(2));
    app.drag_by(from, Vector::new(to.0 - from.0, to.1 - from.1));
}

#[test]
fn a_part_of_a_table_is_copied_with_the_cells_that_were_chosen() {
    let table = "| a | b | c |\n|---|---|---|\n| one | two | three |\n| four | five | six |";
    // From either end.
    for (from, to) in [("two", "six"), ("six", "two")] {
        let mut app = app(table);
        drag(&mut app, from, to);
        assert_eq!(copied(&mut app).0, "\ttwo\tthree\nfour\tfive");
    }
    let mut app = app(table);
    drag(&mut app, "one", "three");
    let (plain, markdown) = copied(&mut app);
    assert_eq!(plain, "one\ttwo", "of one row it is no more than the cells of it");
    assert_eq!(markdown, "| one | two |  |\n| --- | --- | --- |\n");
}

#[test]
fn a_whole_table_is_copied_with_what_is_too_wide_or_too_long_to_show() {
    let names = (0..300).map(|column| format!("| n{column} ")).collect::<Vec<_>>().concat();
    let long = "word ".repeat(4_000);
    let table = format!("{names}|\n{}|\n| {long} |\n", "|---".repeat(300));
    let mut app = app(&table);
    app.press("Ctrl+A");
    let (_, markdown) = copied(&mut app);
    assert!(markdown.contains("| n299 |") && markdown.contains(long.trim_end()));
}

#[test]
fn a_drag_chooses_across_blocks_and_shift_goes_on() {
    let mut app = app("First words\n\n- second item\n- third item");
    let [left, top, ..] = place(&mut app, Role::Document, "Help");
    app.drag_by((left + 1.0, top + 8.0), Vector::new(200.0, 30.0));
    let (plain, _) = copied(&mut app);
    assert_eq!(plain, "First words\n\n• second item");
    app.press("Shift+Down");
    assert!(copied(&mut app).0.ends_with("third item"));
    app.press("Escape");
    app.press("Shift+Left");
    assert_eq!(copied(&mut app).0, "m");
}

#[test]
fn tab_goes_from_link_to_link_and_enter_follows() {
    let mut app = app("# Ink\n\nSee [paper](help:paper), [the web](https://a.example/b) and [the \
         *top*](#ink).");
    app.press("Tab");
    app.press("Enter");
    assert_eq!(opened(), ["paper"]);
    app.press("Tab");
    app.press("Enter");
    let web = app.opened_links();
    assert_eq!(web.len(), 1);
    assert_eq!(web[0].url().as_str(), "https://a.example/b");
}

#[test]
fn a_click_follows_a_link_and_a_drag_over_it_does_not() {
    let mut app = app("[paper](help:paper) and more");
    let [left, top, wide, tall] = place(&mut app, Role::Link, "paper");
    let middle = (left + wide / 2.0, top + tall / 2.0);
    app.drag_by(middle, Vector::new(60.0, 0.0));
    assert_eq!(opened().len(), 0);
    // Long enough after it that this is no double click.
    app.advance(std::time::Duration::from_secs(2));
    press_at(&mut app, middle);
    assert_eq!(opened(), ["paper"]);
}

#[test]
fn space_presses_the_button_that_the_keyboard_is_at() {
    let mut app = app("```sh\ncp a b\n```");
    app.press("Tab");
    app.press("Space");
    assert_eq!(app.clipboard().expect("it was copied").as_text(), Some("cp a b"));
}

#[test]
fn code_has_a_button_that_copies_all_of_it() {
    let mut app = app("Run it:\n\n```sh\none\ntwo\n```");
    app.click(Role::Button, "Copy the code");
    assert_eq!(
        app.clipboard().and_then(|it| it.as_text().map(str::to_owned)),
        Some("one\ntwo".into())
    );
    app.set_clipboard(&crate::clipboard::ClipboardData::text(""));
    // The keyboard goes on from what was clicked.
    app.press("Enter");
    assert_eq!(
        app.clipboard().and_then(|it| it.as_text().map(str::to_owned)),
        Some("one\ntwo".into())
    );
}
