// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of what is wider than the page, stands deep in it, or is empty.

use std::fmt::Write;

use super::choosing::{copied, place};
use super::{Help, app, lines, node};
use crate::access::Role;
use crate::layout::Vector;
use crate::testing::Modifiers;

/// A table of `columns` columns that is wider than any page, each named by
/// its number.
fn wide(columns: usize) -> String {
    let row = |of: &dyn Fn(usize) -> String| {
        (0..columns).fold("|".to_owned(), |row, at| format!("{row} {} |", of(at)))
    };
    let head = row(&|at| format!("Column {at} of the table"));
    format!("{head}\n{}\n{}", row(&|_| "---".into()), row(&|at| format!("[link {at}](help:{at})")))
}

#[test]
fn a_table_wider_than_the_page_scrolls_in_its_frame_by_wheel_and_keys() {
    let mut app = app(&wide(20));
    let x = |app: &mut _, at: usize| {
        place(app, Role::ColumnHeader, &format!("Column {at} of the table"))[0]
    };
    let (page, first) = (place(&mut app, Role::Document, "Help"), x(&mut app, 0));
    app.scroll(Role::ColumnHeader, "Column 1 of the table", Vector::new(60.0, 0.0));
    assert_eq!(x(&mut app, 0), first - 60.0);
    app.press("Tab");
    app.press("Left");
    app.press("Left");
    assert_eq!(x(&mut app, 0), first);
    app.turn_wheel(Role::ColumnHeader, "Column 1 of the table", 1.0, Modifiers::SHIFT);
    assert!(x(&mut app, 0) < first, "Shift turns the wheel sideways");
    app.turn_wheel(Role::ColumnHeader, "Column 1 of the table", -1.0, Modifiers::SHIFT);
    assert_eq!(x(&mut app, 0), first);
    assert_eq!(place(&mut app, Role::Document, "Help"), page, "the page is no wider");
}

#[test]
fn the_keyboard_brings_a_link_far_aside_into_sight() {
    let mut app = app(&wide(20));
    let page = place(&mut app, Role::Document, "Help");
    for _ in 0..20 {
        app.press("Tab");
    }
    let link = place(&mut app, Role::Link, "link 19");
    assert!(link[0] >= page[0] && link[0] + link[2] <= page[0] + page[2], "{link:?} in {page:?}");
}

#[test]
fn a_place_found_at_the_end_of_a_long_line_of_code_comes_into_sight() {
    let mut app = app(&format!("```\n{}needle\nshort\n```", "let it = that; ".repeat(60)));
    app.resize(500, 300);
    let line = |app: &mut _| place(app, Role::Document, "Help");
    let page = line(&mut app);
    app.run(Help::Look("needle".into()));
    app.press("Tab");
    app.press("Ctrl+Shift+Home");
    assert_eq!(line(&mut app), page);
    // Where the code is scrolled to shows by what a press there chooses.
    app.press("Escape");
    app.run(Help::Look("short".into()));
    app.run(Help::Look("needle".into()));
    super::choosing::double_click(&mut app, (page[0] + page[2] - 40.0, page[1] + 20.0));
    assert_eq!(copied(&mut app).0, "needle");
}

#[test]
fn a_table_of_many_columns_and_rows_with_few_words_is_as_small_as_they_are() {
    let rows = "| x |\n".repeat(2_000);
    let table = format!("{}|\n{}|\n{rows}", "| n ".repeat(10_000), "|---".repeat(10_000));
    let start = std::time::Instant::now();
    let mut app = app(&table);
    app.press("Ctrl+A");
    let (plain, _) = super::choosing::copied(&mut app);
    // Twenty million cells, of which twelve thousand have words.
    assert!(plain.len() < 50_000, "{}", plain.len());
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    app.check_accessibility();
}

#[test]
fn a_list_forty_deep_keeps_room_for_its_words() {
    let mut text = String::new();
    for depth in 0..40 {
        let _ = writeln!(text, "{}- item {depth}", "  ".repeat(depth));
    }
    let mut app = app(&text);
    app.resize(260, 900);
    let page = place(&mut app, Role::Document, "Help");
    for depth in 0..15 {
        let item = place(&mut app, Role::ListItem, &format!("item {depth}"));
        assert!(item[3] < 60.0 + 900.0 && item[0] >= page[0], "{depth}: {item:?}");
    }
    app.press("Ctrl+A");
    assert!(copied(&mut app).0.contains("item 39"));
}

#[test]
fn empty_blocks_and_an_empty_text_show_and_copy() {
    for text in
        ["", "#", ">", "-\n-", "1.", "```\n```", "> [!NOTE]", "|a|\n|-|\n||", "- - -\n\n***"]
    {
        let mut app = app(text);
        for key in ["Ctrl+A", "Ctrl+C", "Shift+Right", "Shift+End", "Tab", "Enter", "End", "Escape"]
        {
            app.press(key);
        }
        assert!(lines(&mut app).len() < 3, "{text:?}");
    }
}

#[test]
fn a_code_with_no_lines_is_as_tall_as_one() {
    let mut app = app("```sh\n```\n\nafter");
    let code = node(&mut app, Role::Group, "Code, sh").at.expect("it shows");
    assert!(code[3] >= 32, "{code:?}");
}

#[test]
fn the_bar_under_a_wide_table_scrolls_it() {
    let mut app = app(&wide(20));
    let x = |app: &mut _, at: usize| {
        place(app, Role::ColumnHeader, &format!("Column {at} of the table"))[0]
    };
    let first = x(&mut app, 0);
    // A table is named by its columns.
    let columns: Vec<_> = (0..20).map(|at| format!("Column {at} of the table")).collect();
    let [left, top, _, tall] = place(&mut app, Role::Table, &columns.join(", "));
    let page = place(&mut app, Role::Document, "Help");
    app.press_at((left + 10.0, top + tall - 5.0));
    app.drag_to((page[0] + page[2], top + tall + 80.0));
    app.release_at((page[0] + page[2], top + tall + 80.0));
    assert!(x(&mut app, 0) < first - 900.0, "it is at {}", x(&mut app, 0));
    assert!(x(&mut app, 19) < page[0] + page[2]);
}
