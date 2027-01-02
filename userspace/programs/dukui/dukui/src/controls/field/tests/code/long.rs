// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines too long for their editor: wrapped with their indentation, or
//! scrolled across, and one of megabytes that is laid out in parts. The
//! work is counted here; `speed` measures the times.

use std::cell::Cell;

use super::{Source, text};
use crate::access::Role;
use crate::controls::field::input::LAID_OUT;
use crate::controls::golden::sheets;
use crate::layout::{Size, Vector};
use crate::testing::TestApp;
use crate::{Element, IntoElement, Text, TextDocument, code_editor};

/// Packed JSON of at least `bytes` bytes on one line.
fn packed(bytes: usize) -> String {
    let entry = "{\"name\":\"Duke\",\"kind\":\"greyhound\",\"age\":7},";
    format!("[{}]", entry.repeat(bytes / entry.len() + 1))
}

/// How many layouts `f` made.
fn laid_out_by(app: &mut TestApp, f: impl FnOnce(&mut TestApp)) -> usize {
    let before = LAID_OUT.with(Cell::get);
    f(app);
    app.settle();
    LAID_OUT.with(Cell::get) - before
}

/// Types, scrolls and goes to the end in a line of five megabytes, and says
/// the most layouts one of them made.
fn most_laid_out(wrap: bool) -> usize {
    LAID_OUT.set(0);
    let json = packed(5 * 1024 * 1024);
    let source = Source::new(&json);
    let mut app =
        if wrap { source.dressed(|_, editor| editor.wrap(true)).shown() } else { source.shown() };
    app.resize(600, 400);
    app.settle();
    let opened = LAID_OUT.with(Cell::get);
    let by = if wrap { Vector::new(0.0, 5_000.0) } else { Vector::new(5_000.0, 0.0) };
    let work = [
        opened,
        laid_out_by(&mut app, |app| app.type_text("x")),
        laid_out_by(&mut app, |app| app.scroll(Role::TextField, "Source", by)),
        laid_out_by(&mut app, |app| app.type_text("y")),
        laid_out_by(&mut app, |app| app.press("Ctrl+End")),
        laid_out_by(&mut app, |app| app.type_text("z")),
    ];
    let found = text(&mut app);
    // A document this long is read by its lines and has no value whole.
    assert_eq!(found, "");
    work.into_iter().max().unwrap_or(0)
}

#[test]
fn a_line_of_megabytes_is_laid_out_in_the_parts_in_view() {
    let most = most_laid_out(true);
    assert!(most <= 24, "one step laid out {most} parts");
}

#[test]
fn a_line_of_megabytes_that_scrolls_across_is_too() {
    let most = most_laid_out(false);
    assert!(most <= 24, "one step laid out {most} parts");
}

#[test]
fn a_long_line_scrolls_across_and_wraps_when_it_is_told_to() {
    let line = "word ".repeat(100);
    let mut app = Source::new(&line).shown();
    app.resize(300, 200);
    app.press("End");
    let across = app.caret().expect("the editor has the keyboard").left();
    assert!(across > 250.0, "the caret is at the far end of the box: {across}");
    drop(app);
    let mut app = Source::new(&line).dressed(|_, editor| editor.wrap(true)).shown();
    app.resize(300, 200);
    app.press("Ctrl+End");
    let down = app.caret().expect("the editor has the keyboard").top();
    assert!(down > 100.0, "the caret is some lines down: {down}");
}

/// Wrapped lines, in a narrow editor.
fn wrapped() -> Element<super::Do> {
    let text = "fn sum(numbers: &[u32]) -> u32 {\n    numbers.iter().copied().fold(0, |all, one| all + one)\n\tlet tabs = 1;\n}";
    code_editor(&TextDocument::from(text), super::Do::Edit)
        .accessible_name(Text::verbatim("Source"))
        .line_numbers(true)
        .wrap(true)
        .into_element()
}

#[test]
fn golden_wrapped_lines_keep_their_indentation() {
    sheets("code-wrapped", Size::new(190.0, 150.0), &wrapped());
}

/// A line that goes on past the editor's end.
fn across() -> Element<super::Do> {
    let text = "short\nlet total = first + second + third + fourth;\nshort";
    code_editor(&TextDocument::from(text), super::Do::Edit)
        .accessible_name(Text::verbatim("Source"))
        .line_numbers(true)
        .into_element()
}

#[test]
fn golden_a_line_that_scrolls_across() {
    sheets("code-across", Size::new(190.0, 90.0), &across());
}

#[test]
fn turning_wrapping_on_and_off_keeps_the_line_at_the_top() {
    let line = |at: usize| "word ".repeat(1 + at % 7 * 12) + "\n";
    let code: String = (0..400).map(line).collect();
    let dress: super::Dress =
        |source, editor| editor.wrap(source.follow).on_scroll(super::Do::Seen);
    let source = Source::new(&code).dressed(dress);
    let told = std::rc::Rc::clone(&source.told);
    let top = |app: &mut TestApp| {
        app.advance(std::time::Duration::from_secs(1));
        told.borrow().iter().rev().find_map(|told| match told {
            super::Do::Seen(line) => Some(*line),
            _ => None,
        })
    };
    let mut app = source.shown();
    app.resize(300, 200);
    app.scroll(Role::TextField, "Source", Vector::new(0.0, 4000.0));
    assert_eq!(top(&mut app), Some(222));
    for wrap in [true, false, true] {
        app.run(super::Do::Follow(wrap));
        assert_eq!(top(&mut app), Some(222), "wrapped: {wrap}");
    }
}
