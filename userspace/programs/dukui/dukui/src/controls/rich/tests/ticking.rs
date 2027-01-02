// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the boxes of tasks, which the person ticks in the page.

use super::choosing::{place, press_at};
use super::lines;
use crate::access::Role;
use crate::rich::{BlockId, RichText, SourceMap};
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Text, TextDocument, rich_text,
};

#[derive(Clone, Debug, PartialEq)]
enum List {
    Tick(BlockId, bool),
}

impl Commands for List {
    fn id(&self) -> &'static str {
        "list.tick"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

/// A page whose boxes change its Markdown.
struct Packing {
    source: TextDocument,
    page: RichText,
    lines: SourceMap,
}

impl Component for Packing {
    type Command = List;

    fn view(&self) -> Element<List> {
        rich_text(&self.page)
            .on_tick(List::Tick)
            .accessible_name(Text::verbatim("Help"))
            .into_element()
    }

    fn run(&mut self, List::Tick(task, ticked): List, _: &mut Cx<Packing>) {
        let edit = self.lines.tick(task, ticked, &self.source).expect("the box is there");
        self.source.apply(edit).expect("the edit is of this text");
        (self.page, self.lines) = RichText::from_markdown_mapped(&self.source.to_string());
    }
}

const PACK: &str = "# Pack\n\n- [x] Bed\n- [ ] [Map](https://a.example/) of it\n- Stove\n";

fn packing() -> TestApp {
    let (page, lines) = RichText::from_markdown_mapped(PACK);
    TestApp::showing(Packing { source: TextDocument::from(PACK), page, lines })
}

/// Whether the box of the item `name` is ticked, as the reader hears it.
fn is_ticked(app: &mut TestApp, name: &str) -> bool {
    app.find(Role::CheckBox, name).is_checked()
}

#[test]
fn a_press_on_a_box_ticks_it_and_another_takes_the_tick_away() {
    let mut app = packing();
    app.check_accessibility();
    assert!(is_ticked(&mut app, "Bed") && !is_ticked(&mut app, "Map of it"));
    app.expect_none(Role::CheckBox, "Stove");
    for ticked in [true, false] {
        let [left, top, wide, tall] = place(&mut app, Role::CheckBox, "Map of it");
        press_at(&mut app, (left + wide / 2.0, top + tall / 2.0));
        assert_eq!(is_ticked(&mut app, "Map of it"), ticked);
        assert!(is_ticked(&mut app, "Bed"));
        app.advance(std::time::Duration::from_secs(2));
    }
}

#[test]
fn the_keyboard_goes_over_the_boxes_and_the_links_and_stays_at_what_it_ticked() {
    let mut app = packing();
    app.press("Tab");
    app.press("Space");
    assert!(!is_ticked(&mut app, "Bed"));
    app.press("Space");
    assert!(is_ticked(&mut app, "Bed"));
    app.press("Tab");
    app.press("Enter");
    assert!(is_ticked(&mut app, "Map of it"));
    // The link begins the words of the box that the keyboard is at.
    app.press("Tab");
    assert!(app.find(Role::Link, "Map").has_focus());
    app.press("Shift+Tab");
    app.press("Space");
    assert!(!is_ticked(&mut app, "Map of it"));
}

#[test]
fn boxes_that_the_app_does_not_take_only_show() {
    let mut app = super::app("- [x] Bed\n");
    app.expect_none(Role::CheckBox, "Bed");
    assert_eq!(lines(&mut app), ["Bed"]);
}
