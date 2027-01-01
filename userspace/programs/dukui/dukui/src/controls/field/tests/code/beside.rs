// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands beside the text of a code editor: the gutter, the folds, the
//! scroll bars, and what the app hears of where the text is.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::{Do, LINE, Source, said, text};
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::layout::{Size, Vector};
use crate::testing::{Modifiers, TestApp};
use crate::{
    Diagnostic, Diagnostics, Element, Folds, GutterMark, GutterMarks, IntoElement, Severity, Text,
    TextDocument, code_editor,
};

const CODE: &str = "fn one() {\n    let a = 1;\n    if a > 0 {\n        go();\n    }\n}\nfn two() {\n    stop();\n}\n";

/// `CODE` with numbers, folds by indentation and a mark on its second line.
fn whole() -> TestApp {
    marked().0
}

fn marked() -> (TestApp, Told) {
    let mut source = Source::new(CODE)
        .dressed(|_, editor| editor.line_numbers(true).folds(&Folds::by_indentation()));
    let mark = GutterMark::new(12, "dialog-information", Text::verbatim("The program stops here."))
        .command(Do::Mark(1));
    source.marks = Some(GutterMarks::new(&source.text, [mark]));
    let told = Rc::clone(&source.told);
    let mut app = source.shown();
    app.resize(400, 300);
    app.settle();
    (app, told)
}

/// Presses the control at `x` and line `line` of those in view.
fn press_beside(app: &mut TestApp, x: f64, line: usize) {
    let [left, top, ..] = app.find(Role::TextField, "Source").place().expect("it has a place");
    app.tap_at((f64::from(left) + x, f64::from(top) + 4.0 + (line as f64 + 0.5) * LINE));
}

#[test]
fn a_press_on_a_mark_sends_its_command_and_so_does_the_reader() {
    let (mut app, told) = marked();
    let mark = "Line 2: The program stops here.";
    app.expect(Role::Button, mark);
    app.click(Role::Button, mark);
    app.find(Role::Button, mark).perform(Action::Default);
    app.press("Down");
    app.press("Ctrl+F1");
    app.expect(Role::Label, "The program stops here.");
    app.click(Role::Button, "Stop here");
    assert_eq!(taken(&told), [Do::Mark(1), Do::Mark(1), Do::Mark(1)]);
}

#[test]
fn a_mark_says_what_it_means_to_the_pointer() {
    let mut app = whole();
    let [left, top, wide, high] =
        app.find(Role::Button, "Line 2: The program stops here.").place().expect("it is shown");
    let at = (f64::from(left) + f64::from(wide) / 2.0, f64::from(top) + f64::from(high) / 2.0);
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
    app.advance(Duration::from_millis(700));
    app.expect(Role::Label, "The program stops here.");
}

#[test]
fn a_mark_and_a_mistake_stay_on_their_lines_as_lines_come_before_them() {
    let mut app = whole();
    app.press("Enter");
    app.press("Enter");
    app.expect(Role::Button, "Line 4: The program stops here.");
}

#[test]
fn a_long_line_of_letters_of_two_bytes_folds_as_any_other() {
    let code = format!("x{}\n  b\n", "ä".repeat(6000));
    let dress = |_: &Source, editor| crate::CodeEditor::folds(editor, &Folds::by_indentation());
    let mut app = Source::new(&code).dressed(dress).shown();
    app.expect(Role::Button, "What is under line 1");
    app.press("Down");
    app.press("Ctrl+Shift+[");
    app.expect(Role::Button, "What is under line 1");
}

#[test]
fn folding_hides_the_lines_under_one_and_says_so() {
    let mut app = whole();
    let marker = "What is under line 1";
    assert!(app.find(Role::Button, marker).is_expanded());
    app.click(Role::Button, marker);
    assert!(!app.find(Role::Button, marker).is_expanded());
    assert_eq!(app.find(Role::Button, marker).description(), "4 lines are folded away.");
    app.expect_none(Role::Button, "What is under line 3");
    app.expect(Role::Button, "What is under line 7");
    assert_eq!(text(&mut app), CODE, "the document has all its lines");
    // Down goes past what is folded, and back up says it is there.
    app.press("Down");
    app.type_text("x");
    assert!(text(&mut app).contains("\nx}\nfn two"));
    let before = app.announcements().len();
    app.press("Up");
    assert_eq!(said(&mut app, before), ["4 lines are folded away."]);
    app.find(Role::Button, marker).perform(Action::Default);
    app.expect(Role::Button, "What is under line 3");
}

#[test]
fn a_fold_opens_when_the_cursor_goes_in() {
    let mut app = whole();
    app.click(Role::Button, "What is under line 1");
    app.press("Ctrl+Home");
    app.press("End");
    app.press("Right");
    assert!(app.find(Role::Button, "What is under line 1").is_expanded());
}

#[test]
fn a_line_break_at_the_end_of_a_folded_line_opens_it() {
    let mut app = whole();
    app.click(Role::Button, "What is under line 1");
    app.press("Ctrl+Home");
    app.press("End");
    app.press("Enter");
    app.press("Down");
    app.type_text("|");
    assert!(text(&mut app).contains("{\n    \n    |let a"));
}

#[test]
fn the_fold_commands_say_what_they_did_or_why_not() {
    let mut app = whole();
    for _ in 0..3 {
        app.press("Down");
    }
    let before = app.announcements().len();
    app.press("Ctrl+Alt+[");
    app.press("Ctrl+Alt+]");
    app.press("Ctrl+Alt+]");
    app.run_standard(crate::Standard::FoldAll);
    app.expect_none(Role::Button, "What is under line 3");
    app.run_standard(crate::Standard::UnfoldAll);
    app.expect(Role::Button, "What is under line 3");
    app.press("Ctrl+End");
    app.press("Ctrl+Alt+[");
    assert_eq!(
        said(&mut app, before),
        [
            "One line is folded away.",
            "Unfolded.",
            "Nothing here is folded.",
            "2 parts are folded.",
            "Everything is unfolded.",
            "Nothing here can be folded.",
        ]
    );
}

#[test]
fn a_press_on_the_sign_of_a_fold_opens_it() {
    let mut app = whole();
    app.press("Ctrl+Alt+[");
    let marker = "What is under line 1";
    let [left, _, wide, _] = app.find(Role::Button, marker).place().expect("it is shown");
    let [start, ..] = app.find(Role::TextField, "Source").place().expect("it has a place");
    // The text starts ten past the gutter, and the sign six past the text.
    let after = f64::from(left + wide - start) + 10.0 + 10.0 * super::LETTER + 6.0 + 10.0;
    press_beside(&mut app, after, 0);
    assert!(app.find(Role::Button, marker).is_expanded());
}

type Told = Rc<RefCell<Vec<Do>>>;

/// A log of `lines` lines, whose end the editor follows when `follow`.
fn log(lines: usize, follow: bool) -> (TestApp, Told) {
    let text = "line\n".repeat(lines);
    let mut source = Source::new(&text).dressed(|source, editor| {
        editor.on_scroll(Do::Seen).follow_end(source.follow, Do::Follow).read_only(true)
    });
    source.follow = follow;
    let told = Rc::clone(&source.told);
    let mut app = source.shown();
    app.resize(300, 4 + 4 + 10 * 18);
    app.advance(Duration::from_secs(1));
    taken(&told);
    (app, told)
}

/// What the app was told since this was last asked.
fn taken(told: &Told) -> Vec<Do> {
    std::mem::take(&mut *told.borrow_mut())
}

#[test]
fn a_log_follows_its_end_until_the_person_scrolls_away() {
    let (mut app, told) = log(100, true);
    let at = text(&mut app).len();
    app.run(Do::Put(at..at, "more\nand more\n".to_owned()));
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [Do::Seen(93)], "the last ten of 103 lines show");
    app.scroll(Role::TextField, "Source", Vector::new(0.0, -180.0));
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [Do::Follow(false), Do::Seen(83)]);
    let at = text(&mut app).len();
    app.run(Do::Put(at..at, "still more\n".to_owned()));
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [], "the text holds still");
    app.scroll(Role::TextField, "Source", Vector::new(0.0, 1_000.0));
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [Do::Follow(true), Do::Seen(94)]);
}

#[test]
fn a_scroll_soon_after_another_is_told_once_the_text_rests() {
    let (mut app, told) = log(100, false);
    for _ in 0..3 {
        app.scroll(Role::TextField, "Source", Vector::new(0.0, 180.0));
    }
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [Do::Seen(10), Do::Seen(30)]);
}

#[test]
fn a_log_holds_still_under_the_pointer_that_selects() {
    let (mut app, told) = log(100, true);
    let [left, top, ..] = app.find(Role::TextField, "Source").place().expect("it has a place");
    let at = |line: f64| (f64::from(left) + 20.0, f64::from(top) + line * LINE);
    let button = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    app.pointer(button(true), at(2.5), Modifiers::NONE);
    app.pointer(PointerKind::Move, at(3.5), Modifiers::NONE);
    app.advance(Duration::from_secs(1));
    taken(&told);
    let end = text(&mut app).len();
    app.run(Do::Put(end..end, "more\nand more\n".to_owned()));
    app.pointer(PointerKind::Move, at(4.5), Modifiers::NONE);
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), []);
    app.pointer(button(false), at(4.5), Modifiers::NONE);
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [Do::Seen(93)], "it follows its end again");
}

#[test]
fn a_press_on_the_scroll_bar_goes_there() {
    let (mut app, told) = log(1_000, false);
    let [left, top, wide, high] =
        app.find(Role::TextField, "Source").place().expect("it has a place");
    app.tap_at((f64::from(left + wide) - 5.0, f64::from(top) + f64::from(high) / 2.0));
    app.advance(Duration::from_secs(1));
    let told = taken(&told);
    assert!(
        matches!(told[..], [Do::Seen(line)] if line.abs_diff(495) < 10),
        "half way down is the middle: {told:?}"
    );
}

/// An editor with everything beside its text.
fn everything() -> Element<Do> {
    let document = TextDocument::from(CODE);
    let mistake = Diagnostic::new(47..48, Severity::Mistake, Text::verbatim("Said."));
    let warning = Diagnostic::new(19..20, Severity::Warning, Text::verbatim("Said."));
    let mark = GutterMark::new(0, "dialog-information", Text::verbatim("Said."));
    code_editor(&document, Do::Edit)
        .accessible_name(Text::verbatim("Source"))
        .line_numbers(true)
        .folds(&Folds::by_indentation())
        .gutter(&GutterMarks::new(&document, [mark]))
        .diagnostics(&Diagnostics::new(&document, [mistake, warning]))
        .into_element()
}

#[test]
fn golden_what_is_beside_the_text() {
    sheets("code-beside", Size::new(230.0, 130.0), &everything());
}

#[test]
fn the_app_is_told_what_is_selected_after_the_edit_that_moved_it() {
    let source = Source::new("one two\n").dressed(|_, editor| editor.on_select(Do::Selected));
    let told = Rc::clone(&source.told);
    let mut app = source.shown();
    app.advance(Duration::from_secs(1));
    assert_eq!(taken(&told), [Do::Selected(0..0)], "it is told as the editor opens");
    app.type_text("a");
    assert_eq!(taken(&told), [Do::Selected(1..1)]);
    assert_eq!(text(&mut app), "aone two\n");
    app.press("Ctrl+Shift+Right");
    assert_eq!(taken(&told), [Do::Selected(1..4)]);
    app.press("Shift+Home");
    assert_eq!(taken(&told), [Do::Selected(0..1)]);
}

#[test]
fn larger_letters_show_fewer_lines() {
    let first_in_view = |dress| {
        let mut source = Source::new(&"line\n".repeat(100)).dressed(dress);
        source.follow = true;
        let told = Rc::clone(&source.told);
        let mut app = source.shown();
        app.resize(300, 4 + 4 + 10 * 18);
        app.advance(Duration::from_secs(1));
        app.run(Do::Put(500..500, "line\n".to_owned()));
        app.advance(Duration::from_secs(1));
        taken(&told).pop()
    };
    let usual = first_in_view(|_, editor| {
        editor.line_numbers(true).on_scroll(Do::Seen).follow_end(true, Do::Follow)
    });
    assert_eq!(usual, Some(Do::Seen(92)));
    let twice = first_in_view(|_, editor| {
        editor.letter_size(24.0).line_numbers(true).on_scroll(Do::Seen).follow_end(true, Do::Follow)
    });
    assert_eq!(twice, Some(Do::Seen(97)), "five lines of twice the height");
    let apart = first_in_view(|_, editor| {
        editor.taller_lines(2.0).line_numbers(true).on_scroll(Do::Seen).follow_end(true, Do::Follow)
    });
    assert_eq!(apart, twice, "letters as they were, with twice the room");
}
