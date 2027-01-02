// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The find bar over code: finding, replacing and going to a line, with the
//! keys, the pointer and the reader.

use super::{Do, Source, said, text};
use crate::Standard;
use crate::access::{Action, Role};
use crate::testing::{TestApp, Variants};

const COLORS: &str = "{\n  \"accent\": 1,\n  \"accent-strong\": 2,\n  \"edge\": \"Accent\"\n}\n";

/// An editor of `code` with the bar open for `words`.
fn finding(code: &str, words: &str) -> TestApp {
    let mut app = Source::new(code).shown();
    app.press("Ctrl+F");
    app.type_text(words);
    app
}

/// Waits for the bar to say `count`, for a search that goes on past the
/// frame.
pub(super) fn counts(app: &mut TestApp, count: &str) {
    for _ in 0..2000 {
        app.settle();
        if app.has(Role::Label, count) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.advance(std::time::Duration::from_millis(20));
    }
    app.expect(Role::Label, count);
}

/// Closes the bar and types over what it left selected.
fn typed_over(app: &mut TestApp) -> String {
    app.press("Escape");
    app.type_text("|");
    text(app)
}

#[test]
fn finding_goes_from_match_to_match_and_escape_leaves_it_selected() {
    let mut app = finding(COLORS, "accent");
    counts(&mut app, "1 of 3");
    app.press("Enter");
    counts(&mut app, "2 of 3");
    app.press("F3");
    app.press("F3");
    counts(&mut app, "1 of 3");
    app.press("Shift+F3");
    app.press("Shift+Enter");
    counts(&mut app, "2 of 3");
    assert_eq!(typed_over(&mut app), COLORS.replace("accent-", "|-"));
    app.expect_none(Role::Label, "2 of 3");
    app.expect_none(Role::TextField, "Find");
}

#[test]
fn the_switches_say_what_counts_as_a_match() {
    let mut app = finding(COLORS, "accent");
    app.click(Role::ToggleButton, "Match case");
    assert!(app.find(Role::ToggleButton, "Match case").is_checked());
    counts(&mut app, "1 of 2");
    app.click(Role::ToggleButton, "Match case");
    app.press("Ctrl+A");
    app.type_text("accen");
    counts(&mut app, "1 of 3");
    app.click(Role::ToggleButton, "Whole words");
    counts(&mut app, "Nothing found");
    app.click(Role::ToggleButton, "Whole words");
    app.click(Role::ToggleButton, "Pattern");
    app.click(Role::TextField, "Find");
    app.press("Ctrl+A");
    app.type_text("\"$");
    counts(&mut app, "1 of 1");
    assert_eq!(typed_over(&mut app), COLORS.replace("Accent\"", "Accent|"));
}

#[test]
fn a_selection_is_looked_for_or_looked_in() {
    let mut app = Source::new("one two\none two\none").shown();
    app.press("Shift+Right");
    app.press("Shift+Right");
    app.press("Shift+Right");
    app.press("Ctrl+F");
    assert_eq!(app.find(Role::TextField, "Find").value(), "one");
    counts(&mut app, "1 of 3");
    app.press("Escape");
    app.press("Home");
    app.press("Shift+Down");
    app.press("Shift+Down");
    app.press("Ctrl+F");
    assert_eq!(app.find(Role::TextField, "Find").value(), "one", "lines are no words");
    app.press("Escape");
    app.press("Ctrl+Home");
    app.press("Shift+Down");
    app.press("Shift+Down");
    app.press("Ctrl+F");
    counts(&mut app, "1 of 3");
}

#[test]
fn nothing_is_found_outside_the_selection() {
    let mut app = Source::new("one\none\none").shown();
    app.press("Ctrl+F");
    app.type_text("x");
    let reason = app.find(Role::ToggleButton, "In the selection").reason();
    assert_eq!(reason, "Nothing is selected.");
    app.press("Escape");
    app.press("Down");
    app.press("Shift+End");
    app.press("Shift+Ctrl+End");
    app.press("Ctrl+F");
    app.click(Role::ToggleButton, "In the selection");
    app.click(Role::TextField, "Find");
    app.press("Ctrl+A");
    app.type_text("one");
    counts(&mut app, "1 of 2");
}

#[test]
fn a_wrong_pattern_says_what_and_where() {
    let mut app = finding(COLORS, "a");
    app.click(Role::ToggleButton, "Pattern");
    app.click(Role::TextField, "Find");
    let before = app.announcements().len();
    app.press("Ctrl+A");
    app.type_text("(b");
    let words = "This bracket is never closed, at the 1st letter.";
    app.expect(Role::Label, words);
    assert_eq!(app.find(Role::TextField, "Find").description(), words);
    assert!(said(&mut app, before).contains(&words.to_owned()));
    app.type_text(")|(a");
    app.expect(Role::Label, "This bracket is never closed, at the 5th letter.");
    app.type_text(")");
    counts(&mut app, "1 of 3");
}

#[test]
fn a_match_too_long_to_find_is_said_to_be_left_out() {
    let mut app = finding(&format!("a \"{}\" b", "x y".repeat(6 << 20)), "\"[^\"]*\"| b");
    app.click(Role::ToggleButton, "Pattern");
    counts(&mut app, "1 of 1");
    let words = "Matches longer than 16 MB are left out.";
    app.expect(Role::Label, words);
    assert!(said(&mut app, 0).contains(&words.to_owned()));
}

#[test]
fn replace_takes_one_and_goes_on() {
    let mut app = Source::new(COLORS).shown();
    app.press("Ctrl+H");
    app.type_text("accent");
    app.click(Role::TextField, "Replace with");
    app.type_text("tone");
    app.press("Enter");
    counts(&mut app, "1 of 2");
    assert_eq!(text(&mut app), COLORS.replacen("accent", "tone", 1));
    app.click(Role::Button, "Replace");
    counts(&mut app, "1 of 1");
    assert_eq!(text(&mut app), COLORS.replace("accent", "tone"));
}

#[test]
fn a_backslash_before_a_backslash_is_one() {
    let mut app = finding("a", "a");
    app.click(Role::ToggleButton, "Pattern");
    app.press("Ctrl+H");
    app.click(Role::TextField, "Replace with");
    app.type_text(r"\\n\t\q");
    app.click(Role::Button, "Replace all 1");
    assert_eq!(text(&mut app), "\\n\t\\q");
}

/// A document too large to be searched again with each edit, with `one` at
/// its start and at its end.
fn large() -> TestApp {
    let mut app = finding(&format!("one{}one", " two\n".repeat(1 << 20)), "one");
    counts(&mut app, "1 of 2");
    app
}

#[test]
fn a_match_an_edit_changed_is_not_replaced() {
    let mut app = large();
    app.press("Ctrl+H");
    app.run(Do::Put(1..1, "X".to_owned()));
    app.click(Role::Button, "Replace");
    counts(&mut app, "1 of 1");
    app.press("Ctrl+A");
    app.type_text("oXne");
    counts(&mut app, "1 of 1");
}

#[test]
fn the_matches_are_where_the_text_is_after_an_edit_is_refused() {
    let mut app = large();
    app.click(Role::TextField, "Source");
    app.type_text(&"§".repeat(9));
    app.press("F3");
    app.type_text("|");
    counts(&mut app, "1 found");
}

#[test]
fn replace_all_is_one_edit_and_one_undo() {
    let mut app = Source::new(COLORS).shown();
    app.press("Ctrl+H");
    app.type_text(r"(\w+)nt");
    app.click(Role::ToggleButton, "Pattern");
    app.expect(Role::Button, "Replace all 3");
    app.click(Role::TextField, "Replace with");
    app.type_text(r"$1-\n");
    let before = app.announcements().len();
    app.click(Role::Button, "Replace all 3");
    let after = COLORS.replace("accent", "acce-\n").replace("Accent", "Acce-\n");
    assert_eq!(text(&mut app), after);
    assert!(said(&mut app, before).contains(&"Replaced 3 matches.".to_owned()));
    counts(&mut app, "Nothing found");
    assert_eq!(app.undo_names(), ["Undo Replace"]);
    app.press("Escape");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app), COLORS);
}

#[test]
fn replace_all_takes_matches_of_nothing_and_none_that_overlap() {
    for (code, pattern, with, count, after) in [
        ("aaaaa", "aa", "b", 2, "bba"),
        ("a\nb\n", "^", "> ", 3, "> a\n> b\n> "),
        ("a\r\nb", "$", ";", 2, "a;\r\nb;"),
        ("äb", "x*", "-", 3, "-ä-b-"),
        ("xax", "x*", "-", 2, "-a-"),
        ("ab", "(b)(c)?", "$2$1$$", 1, "ab$"),
    ] {
        let mut app = Source::new(code).shown();
        app.press("Ctrl+H");
        app.type_text(pattern);
        app.click(Role::ToggleButton, "Pattern");
        app.click(Role::TextField, "Replace with");
        app.type_text(with);
        let all = format!("Replace all {count}");
        app.click(Role::Button, &all);
        assert_eq!(text(&mut app), after, "{pattern}");
        app.press("Escape");
        app.press("Ctrl+Z");
        assert_eq!(text(&mut app), code, "{pattern}");
    }
}

#[test]
fn what_is_only_read_is_found_and_not_replaced() {
    let mut app = Source::new(COLORS).dressed(|_, editor| editor.read_only(true)).shown();
    app.press("Ctrl+H");
    app.expect_none(Role::TextField, "Replace with");
    app.press("Ctrl+F");
    app.type_text("edge");
    counts(&mut app, "1 of 1");
    app.press("Tab");
    app.press("Space");
    assert!(app.find(Role::ToggleButton, "Match case").is_checked(), "Tab stays in the bar");
}

#[test]
fn the_reader_uses_the_bar_and_a_closed_bar_still_finds() {
    let mut app = finding(COLORS, "accent");
    let before = app.announcements().len();
    app.find(Role::Button, "Next match").perform(Action::Default);
    assert_eq!(said(&mut app, before), ["2 of 3"]);
    app.find(Role::Button, "Close").perform(Action::Default);
    app.expect_none(Role::Button, "Close");
    app.press("F3");
    app.type_text("|");
    assert_eq!(text(&mut app), COLORS.replace("Accent", "|"));
}

#[test]
fn a_find_opens_the_fold_it_is_in() {
    let code = "a {\n  b\n  c\n}\n";
    let mut app = Source::new(code)
        .dressed(|_, editor| editor.folds(&crate::Folds::by_indentation()))
        .shown();
    app.run_standard(Standard::FoldAll);
    app.find(Role::Button, "What is under line 1");
    assert!(!app.find(Role::Button, "What is under line 1").is_expanded());
    app.press("Ctrl+F");
    app.type_text("c");
    assert!(app.find(Role::Button, "What is under line 1").is_expanded());
}

#[test]
fn go_to_a_line_takes_a_line_and_a_letter() {
    let go = |words: &str| {
        let mut app = Source::new("one\nzwölf\nthree").shown();
        app.press("Ctrl+G");
        assert_eq!(app.find(Role::TextField, "Line").value(), "1:1");
        app.type_text(words);
        app.press("Enter");
        app.expect_none(Role::TextField, "Line");
        app.type_text("|");
        text(&mut app)
    };
    assert_eq!(go("2"), "one\n|zwölf\nthree");
    assert_eq!(go("2:4"), "one\nzwö|lf\nthree");
    assert_eq!(go(" 2 , 99"), "one\nzwölf|\nthree");
    assert_eq!(go("99999999999999999999999"), "one\nzwölf\n|three");
}

#[test]
fn what_is_no_line_goes_nowhere_and_says_why() {
    let mut app = Source::new("one\ntwo").shown();
    app.press("Ctrl+G");
    app.type_text("two");
    let why = "Type the number of a line, as 12, or of a line and a letter in it, as 12:5.";
    assert_eq!(app.find(Role::Button, "Go").reason(), why);
    let before = app.announcements().len();
    app.press("Enter");
    assert_eq!(said(&mut app, before), [why]);
    app.expect(Role::TextField, "Line");
}

#[test]
fn an_edit_moves_what_was_found_and_a_large_text_is_searched_on() {
    let mut app = finding(&"accent here\n".repeat(120_000), "accent");
    counts(&mut app, "1 of 120,000");
    app.press("Enter");
    counts(&mut app, "2 of 120,000");
    app.press("Escape");
    app.type_text("|");
    app.press("Ctrl+F");
    counts(&mut app, "2 of 119,999");
}

/// Shows the editor as the person left it after `keys`.
fn picture(name: &str, (width, height): (u32, u32), keys: impl Fn(&mut TestApp)) {
    let mut app = Source::new(COLORS).dressed(|_, editor| editor.line_numbers(true)).shown();
    app.resize(width, height);
    keys(&mut app);
    app.settle();
    app.snapshot_in(name, Variants::ALL);
}

#[test]
fn golden_the_bar_and_its_matches() {
    picture("code-find", (760, 230), |app| {
        app.press("Ctrl+H");
        app.type_text("accent");
    });
}

#[test]
fn golden_a_wrong_pattern_in_a_narrow_editor() {
    picture("code-find-narrow", (330, 260), |app| {
        app.press("Ctrl+F");
        app.type_text("(b");
        app.click(Role::ToggleButton, "Pattern");
    });
}

#[test]
fn golden_going_to_a_line() {
    picture("code-find-line", (400, 180), |app| {
        app.press("Ctrl+G");
    });
}
