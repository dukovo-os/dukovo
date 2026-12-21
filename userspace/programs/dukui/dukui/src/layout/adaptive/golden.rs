// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of `adaptive` in the 12 variants and at the three size
//! classes (see `testing::Variants`): the Notes window of sheet 7 of the
//! mockups as one pane, two and three.

use super::adaptive;
use crate::layout::{Arrangement, arrange};
use crate::testing::{TestApp, Variants};
use crate::{Attributes, Commands, Component, Element, IntoElement, Text, col, split, text};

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
fn pane(title: &'static str, lines: &[&'static str]) -> Element<Nothing> {
    let rows: Vec<Element<Nothing>> =
        lines.iter().map(|line| text(Text::verbatim(line)).into_element()).collect();
    col![text(Text::verbatim(title)).heading(), arrange(Arrangement::Col, rows).spacing(6.0)]
        .spacing(10.0)
        .padding(12.0)
        .into_element()
}

fn notebooks() -> Element<Nothing> {
    pane("Notebooks", &["All notes", "Personal", "Work", "Recipes", "Trash"])
}

fn notes() -> Element<Nothing> {
    pane("Notes", &["Shopping list", "Standup notes", "Trip ideas", "Budget 2027"])
}

fn note() -> Element<Nothing> {
    pane("Shopping list", &["Milk", "Eggs", "Flour", "Coffee beans"])
}

/// Notes in as many panes as the room has.
struct Notes;

impl Notes {
    fn one_pane(_: &Notes) -> Element<Nothing> {
        notes()
    }

    fn two_panes(_: &Notes) -> Element<Nothing> {
        split![notebooks(), notes()].into_element()
    }

    fn three_panes(_: &Notes) -> Element<Nothing> {
        split![notebooks(), notes(), note()].into_element()
    }
}

impl Component for Notes {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        adaptive(Notes::one_pane)
            .regular(Notes::two_panes)
            .expanded(Notes::three_panes)
            .into_element()
    }

    fn run(&mut self, command: Nothing, _: &mut crate::Cx<Notes>) {
        match command {}
    }
}

#[test]
fn an_adaptive_window_in_its_variants_and_size_classes() {
    let mut app = TestApp::showing(Notes);
    app.settle();
    app.snapshot_in("adaptive", Variants::ALL | Variants::SIZE_CLASSES);
}
