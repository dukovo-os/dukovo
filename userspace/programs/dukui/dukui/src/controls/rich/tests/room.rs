// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the room round a text, which scrolls with it.

use std::fmt::Write;

use super::super::rich_text;
use crate::access::Role;
use crate::rich::RichText;
use crate::testing::TestApp;
use crate::{Component, Cx, Element, Inset, IntoElement, NoCommands, Text};

/// A page with the room of one round its text.
struct Roomy(RichText);

impl Component for Roomy {
    type Command = NoCommands;

    fn view(&self) -> Element<NoCommands> {
        rich_text(&self.0)
            .around(Inset::vertical(18.0).horizontal(24.0))
            .accessible_name(Text::verbatim("Diary"))
            .into_element()
    }

    fn run(&mut self, command: NoCommands, _: &mut Cx<Roomy>) {
        match command {}
    }
}

/// An app with the diary of so many `days`.
fn diary(days: usize) -> TestApp {
    let mut text = "First words.\n\n".to_owned();
    for day in 1..days {
        let _ = write!(text, "Day {day}.\n\n");
    }
    let mut app = TestApp::showing(Roomy(RichText::from_markdown(&text)));
    app.resize(500, 400);
    app
}

/// What is free left of, above, right of and under the blocks in view, in
/// points: less than nothing where they go over the edge.
fn free(app: &mut TestApp) -> [i32; 4] {
    let id = app.find(Role::Document, "Diary").id();
    let tree = app.tree();
    let page = tree.node(id).expect("the text is in the tree");
    let [x, y, wide, tall] = page.at.expect("it shows");
    let blocks: Vec<_> = page.children.iter().filter_map(|id| tree.node(*id)?.at).collect();
    let (first, last) = (blocks[0], blocks[blocks.len() - 1]);
    let (right, foot) = (first[0] + first[2], last[1] + last[3]);
    [first[0] - x, first[1] - y, x + wide - right, y + tall - foot]
}

#[test]
fn the_room_stands_at_the_ends_of_the_text_and_goes_with_it() {
    let mut app = diary(100);
    assert_eq!(free(&mut app)[1], 18);
    assert!(free(&mut app)[3] <= 0, "the words go up to the foot");
    for _ in 0..4 {
        app.press("PageDown");
    }
    let [_, above, _, under] = free(&mut app);
    assert!(above <= 10 && under <= 10, "only what parts two blocks: {above}, {under}");
    app.press("End");
    assert_eq!(free(&mut app)[3], 18);
    app.press("Home");
    assert_eq!(free(&mut app)[1], 18);
}

#[test]
fn the_room_beside_the_text_is_the_same_with_a_bar_and_without_and_both_ways() {
    for language in ["en-US", "ar"] {
        for days in [2, 100] {
            let mut app = diary(days);
            app.set_languages(&[language], language);
            let [left, _, right, _] = free(&mut app);
            assert_eq!((left, right), (24, 24), "{language}, {days} days");
        }
    }
}
