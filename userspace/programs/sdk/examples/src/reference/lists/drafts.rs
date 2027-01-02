// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines between the rows of a list, by the drafts of a play of which one
//! was written beside the others and taken into them later.

use dukui::access::Role;
use dukui::graph::{Lanes, LanesBuilder};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Drafts {
    lanes: Lanes,
}

#[derive(Commands)]
enum DraftsCommand {}

// ANCHOR: LanesBuilder
// ANCHOR: Lanes
/// Each draft names the rows that it was made from.
fn lanes() -> Lanes {
    let mut builder = LanesBuilder::new();
    builder.push([Some(1), Some(2)]);
    builder.push([Some(3)]);
    builder.push([Some(3)]);
    builder.push([]);
    builder.finish()
}
// ANCHOR_END: Lanes
// ANCHOR_END: LanesBuilder

impl Drafts {
    fn drafts(&self) -> Keys<u32> {
        (0..4).collect()
    }

    // ANCHOR: graph_cell
    fn draft(&self, &number: &u32) -> Element<DraftsCommand> {
        let cell = graph_cell(&self.lanes, number as usize);
        let cell = if number == 0 { cell.current() } else { cell };
        row![cell, text(t!("drafts-draft", number = 4 - number))].into_element()
    }
    // ANCHOR_END: graph_cell
}

impl Component for Drafts {
    type Command = DraftsCommand;

    fn view(&self) -> Element<DraftsCommand> {
        list(Self::drafts, Self::draft).accessible_name(t!("drafts-title")).into_element()
    }

    fn run(&mut self, command: DraftsCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn graph_cell_picture() -> App {
    shown(|| Drafts { lanes: lanes() }, 220.0, 130.0)
}

#[test]
fn a_piece_of_the_graph_is_read_with_its_row() {
    let mut app = TestApp::new(graph_cell_picture());
    let read = app.find(Role::ListItem, "Draft 4").description();
    assert!(read.starts_with("You are here. Lane 1. Nothing above leads here."), "{read}");
}
