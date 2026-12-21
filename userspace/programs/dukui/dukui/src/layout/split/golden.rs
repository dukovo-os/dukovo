// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a split in the 12 variants and at the three size
//! classes (see `testing::Variants`): the Notes window of sheet 7 of the
//! mockups with its notebooks pane folded to a rail.

use super::pane;
use crate::layout::{Arrangement, arrange};
use crate::testing::{TestApp, Variants};
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text, col, text};

#[derive(Clone, Debug, PartialEq)]
enum Nothing {}

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

/// A column of `title` and the lines under it.
fn lines(title: &'static str, rows: &[&'static str]) -> Element<Nothing> {
    let rows: Vec<Element<Nothing>> =
        rows.iter().map(|row| text(Text::verbatim(row)).into_element()).collect();
    col![text(Text::verbatim(title)).heading(), arrange(Arrangement::Col, rows).spacing(6.0)]
        .spacing(10.0)
        .padding(12.0)
        .into_element()
}

struct Notes;

impl Component for Notes {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        crate::split![
            pane(lines("Notebooks", &["All notes", "Personal", "Work", "Recipes", "Trash"]))
                .min_width(140.0)
                .collapsible()
                .title(Text::verbatim("Notebooks")),
            pane(lines("Notes", &["Shopping list", "Standup notes", "Trip ideas", "Budget 2027"]))
                .min_width(160.0),
            lines("Shopping list", &["Milk", "Eggs", "Flour", "Coffee beans"]),
        ]
        .id("golden-notes")
        .into_element()
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Notes>) {
        match command {}
    }
}

#[test]
fn a_split_with_a_collapsed_pane_in_its_variants_and_size_classes() {
    let mut app = TestApp::showing(Notes);
    app.settle();
    // The panes hold no controls, so the first handle is the window's first stop.
    assert_eq!(app.focused().expect("a stop has the focus").text(), "Resize panes");
    app.press("Enter");
    app.settle();
    app.snapshot_in("split-collapsed", Variants::ALL | Variants::SIZE_CLASSES);
}
