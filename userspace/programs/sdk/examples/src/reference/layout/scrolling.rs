// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scrolling, by the steps of a recipe.

use dukui::access::Role;
use dukui::layout::Edge;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{col, text};

use crate::shown;

#[derive(Default)]
struct Steps {
    read: f64,
}

#[derive(Commands)]
enum StepCommand {
    /// Notes how far the steps are read.
    #[command(internal)]
    Read(ScrollPosition),
}

impl Component for Steps {
    type Command = StepCommand;

    fn view(&self) -> Element<StepCommand> {
        let steps = (1..=12).map(|n| text(t!("step-do", n = n)).key(n));
        // ANCHOR: scroll
        // ANCHOR: ScrollPosition
        scroll(col(steps).spacing(Space::Related).padding(Space::Margin))
            .on_scroll(StepCommand::Read)
            // ANCHOR_END: ScrollPosition
            // ANCHOR: Snap
            .snap(Snap::Items)
            // ANCHOR_END: Snap
            // ANCHOR: layout-Edge
            .anchor(Edge::Top)
            // ANCHOR_END: layout-Edge
            // ANCHOR_END: scroll
            .into_element()
    }

    fn run(&mut self, command: StepCommand, _cx: &mut Cx<Self>) {
        match command {
            StepCommand::Read(position) => self.read = position.fraction().y,
        }
    }
}

#[dukui::preview]
fn scroll_picture() -> App {
    shown(Steps::default, 240.0, 130.0)
}

#[test]
fn the_first_step_shows() {
    let mut app = TestApp::showing(Steps::default());
    app.expect(Role::Label, "Step 1");
}
