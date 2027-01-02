// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app puts between the lines.

use super::*;
use crate::layout::Vector;

fn with_notes(view: DiffEditor<Do>) -> DiffEditor<Do> {
    let words = |words| crate::text(Text::verbatim(words));
    view.note(Side::New, 19, col![words("Is it the word?"), button(Do::Reply)]).note(
        Side::Old,
        2,
        words("A note on a line that is folded"),
    )
}

#[test]
fn a_note_stands_under_its_line_and_moves_what_is_below() {
    let (mut app, told) = Review::new(&versions()).dressed(with_notes).shown(600);
    let [.., y, _, height] = place(&mut app, CAME);
    let [.., note, _, high] =
        app.find(Role::Label, "Is it the word?").place().expect("a place").map(f64::from);
    let next = place(&mut app, "Line 21, line 21")[1];
    assert!(note >= y + height && next >= note + high, "{y} {note} {next}");
    app.click(Role::Button, "Reply");
    assert_eq!(told.take(), [Do::Reply]);
}

#[test]
fn a_note_scrolls_with_its_line() {
    let (mut app, _) = Review::new(&versions()).dressed(with_notes).shown(600);
    let apart = |app: &mut TestApp| {
        let note = app.find(Role::Label, "Is it the word?").place().expect("a place")[1];
        f64::from(note) - place(app, CAME)[1]
    };
    let before = apart(&mut app);
    app.scroll(Role::List, "Changes", Vector::new(0.0, 30.0));
    assert_eq!(apart(&mut app), before);
}

#[test]
fn the_reader_comes_to_a_note_after_its_line() {
    let (mut app, _) = Review::new(&versions()).dressed(with_notes).shown(600);
    let id = app.find(Role::List, "Changes").id();
    let tree = app.tree();
    let list = tree.node(id).expect("the list");
    let mut names = Vec::new();
    let mut left: Vec<u32> = list.children.iter().rev().copied().collect();
    while let Some(id) = left.pop() {
        let node = tree.node(id).expect("a node of the tree");
        names.push(if node.name.is_empty() { node.lines.join(" ") } else { node.name.clone() });
        left.extend(node.children.iter().rev());
    }
    let at = |words: &str| names.iter().position(|name| name.contains(words)).expect(words);
    assert!(at("line twenty") < at("Is it the word?"), "{names:?}");
    assert!(at("Is it the word?") < at("Reply"));
    assert!(at("Reply") < at("21"));
}

#[test]
fn a_note_on_a_folded_line_stands_under_the_fold() {
    let (mut app, _) = Review::new(&versions()).dressed(with_notes).shown(600);
    app.press("Ctrl+Home");
    app.expect(Role::Label, "A note on a line that is folded");
}

#[test]
fn notes_that_come_keep_what_is_in_view() {
    let (mut app, _) = Review::new(&versions()).dressed(with_notes).shown(600);
    app.press("Ctrl+End");
    let before = app.names(Role::ListItem);
    app.run(Do::Again);
    assert_eq!(app.names(Role::ListItem), before);
}

#[test]
fn a_note_is_as_wide_as_its_side() {
    for (width, lanes) in [(600, 1.0), (900, 2.0)] {
        fn note(view: DiffEditor<Do>) -> DiffEditor<Do> {
            view.note(Side::New, 19, crate::text(Text::verbatim("Is it the word?")))
        }
        let (mut app, _) = Review::new(&versions()).dressed(note).shown(width);
        let [left, _, wide, _] = place(&mut app, CAME);
        let note = app.find(Role::Label, "Is it the word?").place().expect("a place");
        let [from, _, of_note, _] = note.map(f64::from);
        assert!(from > left && from + of_note <= left + wide, "{width}");
        assert!(of_note > f64::from(width) / lanes - 110.0, "{width}: {of_note}");
    }
}
