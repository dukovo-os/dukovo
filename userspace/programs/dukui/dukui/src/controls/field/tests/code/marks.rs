// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Decorations, diagnostics and what the app says of a word: their cards,
//! their keys and what the reader hears, and where they are after edits.

use std::time::Duration;

use super::{Do, SIGNS, Source, point, said, text};
use crate::access::Role;
use crate::controls::field::editor::LOOKED_AT;
use crate::controls::golden::sheets;
use crate::layout::Size;
use crate::style::Token;
use crate::testing::TestApp;
use crate::{
    Decoration, Decorations, Diagnostic, Diagnostics, Element, IntoElement, Severity, Text,
    TextDocument, text as words,
};

const CODE: &str = "fn main( {\n    let total = 1;\n}\n";

/// `CODE` with a mistake at its bracket and a warning at its variable.
fn checked() -> Source {
    let mut source = Source::new(CODE);
    source.diagnostics = Some(Diagnostics::new(
        &source.text,
        [
            Diagnostic::new(19..24, Severity::Warning, Text::verbatim("This name is never used.")),
            Diagnostic::new(
                7..8,
                Severity::Mistake,
                Text::verbatim("This bracket is never closed."),
            )
            .fix(Do::Fix(8..8, ")".to_owned())),
        ],
    ));
    source
}

#[test]
fn resting_on_a_mistake_shows_its_words_and_its_fix() {
    let mut app = checked().shown();
    point(&mut app, 0, 7, SIGNS);
    app.expect_none(Role::Label, "This bracket is never closed.");
    app.advance(Duration::from_millis(700));
    app.expect(Role::Label, "This bracket is never closed.");
    app.click(Role::Button, "Close the bracket");
    assert!(text(&mut app).starts_with("fn main() {"));
    app.press("Ctrl+F");
    app.expect(Role::TextField, "Find");
    app.press("Escape");
    app.advance(Duration::from_millis(400));
    app.expect_none(Role::Label, "This bracket is never closed.");
}

#[test]
fn a_place_with_nothing_to_say_has_no_card() {
    let mut app = checked().shown();
    let before = app.surfaces().len();
    point(&mut app, 0, 1, SIGNS);
    app.advance(Duration::from_secs(1));
    assert_eq!(app.surfaces().len(), before);
}

#[test]
fn f8_goes_from_one_problem_to_the_next_and_round_and_says_each() {
    let mut app = checked().shown();
    let before = app.announcements().len();
    app.press("F8");
    app.press("F8");
    app.press("F8");
    app.press("Shift+F8");
    assert_eq!(
        said(&mut app, before),
        [
            "Mistake: This bracket is never closed.",
            "Warning: This name is never used.",
            "Mistake: This bracket is never closed.",
            "Warning: This name is never used.",
        ]
    );
    app.type_text("x");
    assert!(text(&mut app).contains("let xtotal"));
}

#[test]
fn the_cursor_coming_into_a_mistake_says_it_once() {
    let mut app = checked().shown();
    let before = app.announcements().len();
    for _ in 0..9 {
        app.press("Right");
    }
    assert_eq!(said(&mut app, before), ["Mistake: This bracket is never closed."]);
}

#[test]
fn show_details_opens_the_card_at_the_cursor_with_its_fix_in_reach() {
    let mut app = checked().shown();
    app.press("F8");
    app.press("Ctrl+F1");
    app.expect(Role::Label, "This bracket is never closed.");
    assert!(app.find(Role::Button, "Close the bracket").has_focus());
    app.press("Escape");
    app.expect_none(Role::Label, "This bracket is never closed.");
    app.press("Ctrl+Home");
    let before = app.announcements().len();
    app.press("Ctrl+F1");
    assert_eq!(said(&mut app, before), ["There is nothing to say about this place."]);
}

#[test]
fn next_problem_says_why_it_cannot_run_where_there_is_none() {
    let mut source = Source::new(CODE);
    source.diagnostics = Some(Diagnostics::new(&source.text, []));
    let mut app = source.shown();
    let before = app.announcements().len();
    app.press("F8");
    assert_eq!(said(&mut app, before), ["No problem is marked in this text."]);
}

/// What `Source` says of a word: the name `total` alone.
fn about(source: &Source, at: usize) -> Option<Element<Do>> {
    let text = source.text.to_string();
    let known = text.find("total").is_some_and(|start| (start..start + 5).contains(&at));
    known.then(|| words(Text::verbatim("total: a number")).into_element())
}

#[test]
fn the_app_says_what_it_knows_of_the_word_rested_on() {
    let mut app = Source::new(CODE).dressed(|_, editor| editor.about(about)).shown();
    point(&mut app, 1, 10, 6.0);
    app.advance(Duration::from_millis(700));
    app.expect(Role::Label, "total: a number");
    point(&mut app, 1, 5, 6.0);
    app.advance(Duration::from_millis(400));
    app.expect_none(Role::Label, "total: a number");
    app.press("Ctrl+Home");
    let before = app.announcements().len();
    app.press("Ctrl+F1");
    assert_eq!(said(&mut app, before), ["There is nothing to say about this place."]);
    app.press("Down");
    app.press("End");
    app.press("Ctrl+Left");
    app.press("Ctrl+Left");
    app.press("Ctrl+F1");
    app.expect(Role::Label, "total: a number");
}

#[test]
fn a_mistake_stays_on_its_text_through_edits_beside_it() {
    let mut app = checked().shown();
    app.type_text("pub ");
    app.run(Do::Put(0..0, "// The start.\n".to_owned()));
    let before = app.announcements().len();
    app.press("Ctrl+Home");
    app.press("F8");
    assert_eq!(said(&mut app, before), ["Mistake: This bracket is never closed."]);
    app.type_text("|");
    assert!(text(&mut app).starts_with("// The start.\npub fn main|( {"));
}

#[test]
fn a_mistake_is_on_its_text_when_the_app_does_another_edit_than_was_typed() {
    let mut app = checked().shown();
    app.type_text("¤");
    app.press("F8");
    app.type_text("|");
    assert!(text(&mut app).starts_with("abfn main|( {"));
}

#[test]
fn a_frame_looks_only_at_the_marks_in_view() {
    let lines = 10_000;
    let mut source = Source::new(&"let a = 1;\n".repeat(lines));
    let marks = (0..lines).map(|line| Decoration::new(line * 11..line * 11 + 3).color(Token::Link));
    source.decorations = Some(Decorations::new(&source.text, marks));
    let mut app = source.shown();
    app.press("Ctrl+End");
    LOOKED_AT.set(0);
    app.type_text("x");
    app.settle();
    app.drawn_twice();
    let looked = LOOKED_AT.get();
    assert!(looked < 1_000, "a key and its frame looked at {looked} marks");
}

/// Text with every look, and a problem of each severity.
fn every_look() -> Element<Do> {
    let text = "fn sum(a: u32) {\n    a + missing\n    let ago = 2;\n    todo!()\n}";
    let document = TextDocument::from(text);
    let at = |word: &str| {
        let start = text.find(word).expect("the word is there");
        start..start + word.len()
    };
    let decorations = Decorations::new(
        &document,
        [
            Decoration::new(at("fn")).color(Token::Link),
            Decoration::new(at("sum(a: u32)")).ground(Token::WarnSoft),
            Decoration::new(at("u32")).color(Token::Ok),
            Decoration::new(at("todo!()")).boxed(),
        ],
    );
    let found = |word: &str, severity| Diagnostic::new(at(word), severity, Text::verbatim("Said."));
    let diagnostics = Diagnostics::new(
        &document,
        [
            found("missing", Severity::Mistake),
            found("ago", Severity::Warning),
            found("todo", Severity::Note),
        ],
    );
    crate::code_editor(&document, Do::Edit)
        .accessible_name(Text::verbatim("Source"))
        .decorations(&decorations)
        .diagnostics(&diagnostics)
        .into_element()
}

#[test]
fn golden_marks_in_their_variants() {
    sheets("code-marks", Size::new(190.0, 110.0), &every_look());
}

fn card_of(app: &mut TestApp) {
    app.press("F8");
    app.press("Ctrl+F1");
}

#[test]
fn golden_images_of_the_card_of_a_mistake() {
    let mut app = checked().shown();
    app.resize(380, 220);
    card_of(&mut app);
    app.settle();
    app.snapshot_in("code-card", crate::testing::Variants::ALL);
}
