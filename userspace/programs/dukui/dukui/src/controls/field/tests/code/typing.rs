// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the keys do in code: indentation, brackets, whole lines, comments
//! and lists, and how one leaves an editor that keeps Tab.

use super::{Dress, Source, said, text};
use crate::access::Role;
use crate::controls::golden::sheets;
use crate::layout::Size;
use crate::testing::TestApp;
use crate::{Element, Indent, IntoElement, Standard, Text, TextDocument, button, code_editor, col};

/// An editor of `code` with the cursor at `|`.
fn typing(code: &str, dress: Dress) -> TestApp {
    let at = code.find('|').expect("it says where the cursor is");
    let document = code.replacen('|', "", 1);
    let mut app = Source::new(&document).dressed(dress).shown();
    for _ in 0..document[..at].chars().count() {
        app.press("Right");
    }
    app
}

/// The text with `|` where the cursor is.
fn now(app: &mut TestApp) -> String {
    app.type_text("|");
    text(app)
}

/// Presses `keys` one after another in `code` and says what comes of it.
fn pressed(code: &str, dress: Dress, keys: &[&str]) -> String {
    let mut app = typing(code, dress);
    for key in keys {
        app.press(key);
    }
    now(&mut app)
}

/// Pairs, `//` comments and two spaces, as many languages have.
const BRACED: Dress = |_, editor| {
    editor
        .indent(Indent::Spaces(2))
        .pairs([('(', ')'), ('{', '}'), ('"', '"')])
        .comments(Some("//"), Some(("/*", "*/")))
};

#[test]
fn enter_keeps_the_indentation_and_goes_in_after_a_bracket() {
    assert_eq!(pressed("  let a = 1;|", BRACED, &["Enter"]), "  let a = 1;\n  |");
    assert_eq!(pressed("  if a {|", BRACED, &["Enter"]), "  if a {\n    |");
    assert_eq!(pressed("  if a {|}", BRACED, &["Enter"]), "  if a {\n    |\n  }");
    assert_eq!(pressed(" | a", BRACED, &["Enter"]), " \n | a", "no more than is before it");
    assert_eq!(pressed("a\r\n  b|", BRACED, &["Enter"]), "a\r\n  b\r\n  |");
    let colon: Dress = |_, editor| editor.indents_after(|line| line.ends_with(':'));
    assert_eq!(pressed("if a:|", colon, &["Enter"]), "if a:\n    |");
}

#[test]
fn what_an_edit_leaves_selected_is_offered_as_it_then_is() {
    let mut app = typing("|  a\n  ä", BRACED);
    app.set_middle_click_paste(true);
    app.press("Ctrl+A");
    app.press("Shift+Tab");
    assert_eq!(text(&mut app), "a\nä");
    assert_eq!(app.primary_selection().as_deref(), Some("a\nä"));
    app.press("Tab");
    assert_eq!(app.primary_selection().as_deref(), Some("  a\n  ä"));
}

#[test]
fn tab_goes_to_the_next_stop_and_indents_the_lines_selected() {
    assert_eq!(pressed("a|", BRACED, &["Tab"]), "a |");
    assert_eq!(pressed("ab|", BRACED, &["Tab"]), "ab  |");
    let tabs: Dress = |_, editor| editor.indent(Indent::Tabs);
    assert_eq!(pressed("a|", tabs, &["Tab"]), "a\t|");
    let mut app = typing("a\n|b\n\n  c\nd", BRACED);
    app.press("Shift+Down");
    app.press("Shift+Down");
    app.press("Shift+Down");
    app.press("Tab");
    assert_eq!(text(&mut app), "a\n  b\n\n    c\nd");
    assert_eq!(app.undo_names(), ["Undo Indent"]);
    app.press("Shift+Tab");
    app.press("Shift+Tab");
    assert_eq!(text(&mut app), "a\nb\n\nc\nd");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app), "a\n  b\n\n    c\nd".replace("  b", "b").replace("    c", "  c"));
}

#[test]
fn going_out_a_level_takes_the_spaces_before_a_tab_with_it() {
    assert_eq!(pressed(" \ta|", BRACED, &["Shift+Tab"]), "a|");
    assert_eq!(pressed("\t a|", BRACED, &["Shift+Tab"]), " a|");
    assert_eq!(pressed("   \ta|", BRACED, &["Shift+Tab"]), " \ta|");
}

#[test]
fn a_letter_after_an_undo_goes_to_one_place() {
    let mut app = typing("|ab\ncd", BRACED);
    app.press("Ctrl+A");
    app.press("Tab");
    app.press("Ctrl+Z");
    app.type_text("x");
    assert_eq!(text(&mut app), "xab\ncd");
    app.press("Ctrl+Z");
    app.press("Ctrl+A");
    app.type_text("(");
    app.press("Ctrl+Z");
    app.type_text("x");
    assert_eq!(text(&mut app), "xab\ncd");
}

#[test]
fn a_long_line_of_letters_of_two_bytes_is_typed_in_as_any_other() {
    // A line is read a number of bytes at a time, and each such cut falls
    // inside a letter here.
    let line = format!("x{}", "ä".repeat(6000));
    let gone = pressed(&format!("|    {line}"), BRACED, &["Shift+Tab"]);
    assert_eq!(gone, format!("|  {line}"));
    let lists: Dress = |_, editor| editor.lists(true);
    let next = pressed(&format!("- |{line}"), lists, &["Enter"]);
    assert_eq!(next, format!("- \n- |{line}"));
}

#[test]
fn an_opening_bracket_brings_its_pair_and_a_closing_one_is_gone_past() {
    let typed = |code: &str, text: &str| {
        let mut app = typing(code, BRACED);
        for letter in text.chars() {
            app.type_text(&letter.to_string());
        }
        now(&mut app)
    };
    assert_eq!(typed("|", "f("), "f(|)");
    assert_eq!(typed("|", "f(a)"), "f(a)|");
    assert_eq!(typed("|a", "("), "(|a", "a letter follows");
    assert_eq!(typed("|", "it\"s"), "it\"s|", "a quote after a letter is alone");
    assert_eq!(typed("  a {\n    |", "}"), "  a {\n  }|");
    assert_eq!(pressed("f(|)", BRACED, &["Backspace"]), "f|");
    let mut app = typing("|word", BRACED);
    app.press("Shift+End");
    app.type_text("(");
    app.type_text("\"");
    assert_eq!(text(&mut app), "(\"word\")", "around what is selected, which stays so");
}

#[test]
fn what_is_selected_backward_stays_so() {
    let mut app = typing("word|", BRACED);
    app.press("Shift+Home");
    app.type_text("(");
    app.press("Shift+Right");
    assert_eq!(now(&mut app), "(w|)");
    drop(app);
    let mut app = typing("a\nb|", BRACED);
    app.press("Ctrl+Shift+Home");
    app.press("Tab");
    app.press("Shift+Right");
    assert_eq!(now(&mut app), " |");
}

#[test]
fn a_run_of_typing_with_pairs_is_one_step() {
    let mut app = typing("|", BRACED);
    for letter in "f(a)".chars() {
        app.type_text(&letter.to_string());
    }
    assert_eq!(app.undo_names(), ["Undo Typing"]);
}

#[test]
fn the_commands_on_lines_take_every_line_selected() {
    let mut app = typing("one\ntw|o\nthree\nfour", BRACED);
    app.press("Shift+Down");
    app.press("Ctrl+Shift+Up");
    assert_eq!(text(&mut app), "two\nthree\none\nfour");
    app.press("Ctrl+Shift+Up");
    assert_eq!(text(&mut app), "two\nthree\none\nfour", "they are at the top");
    app.press("Ctrl+Shift+Down");
    app.press("Ctrl+Shift+Down");
    assert_eq!(text(&mut app), "one\nfour\ntwo\nthree");
    app.press("Ctrl+D");
    assert_eq!(text(&mut app), "one\nfour\ntwo\nthree\ntwo\nthree");
    app.press("Ctrl+Shift+K");
    assert_eq!(text(&mut app), "one\nfour\ntwo\nthree");
    assert_eq!(
        app.undo_names(),
        [
            "Undo Delete Line",
            "Undo Duplicate",
            "Undo Move Line Down",
            "Undo Move Line Down",
            "Undo Move Line Up"
        ]
    );
    drop(app);
    assert_eq!(pressed("a\r\nb|", BRACED, &["Ctrl+Shift+Up"]), "b|\r\na");
}

#[test]
fn toggle_comment_comments_and_takes_it_back() {
    let mut app = typing("|  a\n\n    b\n", BRACED);
    app.press("Shift+Down");
    app.press("Shift+Down");
    app.press("Shift+Down");
    app.press("Ctrl+/");
    assert_eq!(text(&mut app), "  // a\n\n  //   b\n");
    app.press("Ctrl+/");
    assert_eq!(text(&mut app), "  a\n\n    b\n");
    drop(app);
    let css: Dress = |_, editor| editor.comments(None, Some(("/*", "*/")));
    assert_eq!(pressed("  a|", css, &["Ctrl+/"]), "  /* a| */");
    assert_eq!(pressed("  /* a| */", css, &["Ctrl+/"]), "  a|");
}

#[test]
fn a_command_that_cannot_run_says_why() {
    let mut app = typing("|a", |_, editor| editor);
    let before = app.announcements().len();
    app.press("Ctrl+/");
    assert_eq!(said(&mut app, before), ["This kind of text has no comments."]);
    let mut app = {
        drop(app);
        typing("|a", |_, editor| editor.read_only(true))
    };
    let before = app.announcements().len();
    app.press("Ctrl+D");
    assert_eq!(text(&mut app), "a");
    assert_eq!(said(&mut app, before).len(), 1);
}

#[test]
fn enter_goes_on_with_a_list_and_ends_it() {
    let lists: Dress = |_, editor| editor.lists(true);
    assert_eq!(pressed("- milk|", lists, &["Enter"]), "- milk\n- |");
    assert_eq!(pressed("9. milk|", lists, &["Enter"]), "9. milk\n10. |");
    assert_eq!(pressed("- milk|", lists, &["Enter", "Enter"]), "- milk\n|");
    assert_eq!(pressed("milk|", lists, &["Enter"]), "milk\n|");
}

/// An editor between two buttons.
struct Between(TextDocument, bool);

impl crate::Component for Between {
    type Command = super::Do;

    fn view(&self) -> Element<super::Do> {
        col![
            button(super::Do::Mark(0)),
            code_editor(&self.0, super::Do::Edit)
                .accessible_name(Text::verbatim("Source"))
                .read_only(self.1)
                .into_element(),
            button(super::Do::Fix(0..0, String::new())),
        ]
        .into_element()
    }

    fn run(&mut self, command: super::Do, _: &mut crate::Cx<Between>) {
        if let super::Do::Edit(edit) = command {
            self.0.apply(edit).expect("the editor's edit fits");
        }
    }
}

#[test]
fn f6_leads_out_of_an_editor_that_keeps_tab() {
    let mut app = TestApp::showing(Between(TextDocument::from("a"), false));
    app.settle();
    app.press("Tab");
    assert!(app.find(Role::TextField, "Source").has_focus());
    app.press("Tab");
    assert!(app.find(Role::TextField, "Source").has_focus());
    app.press("F6");
    assert!(app.find(Role::Button, "Close the bracket").has_focus());
    app.press("Shift+Tab");
    app.press("Shift+F6");
    assert!(app.find(Role::Button, "Stop here").has_focus());
}

#[test]
fn tab_leads_out_of_an_editor_nothing_is_typed_in() {
    let mut app = TestApp::showing(Between(TextDocument::from("a"), true));
    app.settle();
    app.press("Tab");
    app.press("Tab");
    assert!(app.find(Role::Button, "Close the bracket").has_focus());
}

/// A cursor beside a bracket whose pair is lines away.
fn brackets() -> Element<super::Do> {
    let document = TextDocument::from("sum([\n  first(1),\n  second,\n])");
    code_editor(&document, super::Do::Edit)
        .accessible_name(Text::verbatim("Source"))
        .chosen(Some(4..4))
        .into_element()
}

#[test]
fn golden_a_bracket_and_its_pair() {
    sheets("code-brackets", Size::new(150.0, 90.0), &brackets());
}

#[test]
fn a_standard_nothing_was_asked_of_changes_nothing() {
    let mut app = typing("|only", BRACED);
    app.run_standard(Standard::MoveLineDown);
    assert_eq!(text(&mut app), "only");
}
