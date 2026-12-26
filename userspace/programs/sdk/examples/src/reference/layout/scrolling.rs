// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scrolling, by the steps of a recipe that grows.

use dukui::access::Role;
use dukui::layout::Edge;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Steps {
    count: u32,
    read: f64,
}

impl Default for Steps {
    fn default() -> Steps {
        Steps { count: 12, read: 0.0 }
    }
}

#[derive(Commands)]
enum StepCommand {
    /// Adds a step to the recipe.
    Add,
    /// Notes how far the steps are read.
    #[command(internal)]
    Read(ScrollPosition),
}

impl Component for Steps {
    type Command = StepCommand;

    fn view(&self) -> Element<StepCommand> {
        let steps = (1..=self.count).map(|n| text(t!("step-do", n = n)).key(n));
        // ANCHOR: scroll
        let steps = scroll(col(steps))
            .on_scroll(StepCommand::Read)
            // ANCHOR: Snap
            // Comes to rest at the start of a step.
            .snap(Snap::Items)
            // ANCHOR_END: Snap
            // ANCHOR: layout-Edge
            // Follows the last step as steps come in, while the person is there.
            .anchor(Edge::Bottom);
        // ANCHOR_END: layout-Edge
        // ANCHOR_END: scroll
        col![steps.into_element().height(Length::Fill), button(StepCommand::Add)]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: StepCommand, _cx: &mut Cx<Self>) {
        match command {
            StepCommand::Add => self.count += 1,
            StepCommand::Read(position) => self.keep(position),
        }
    }
}

impl Steps {
    // ANCHOR: ScrollPosition
    /// Keeps how far down the person is, from 0 to 1.
    fn keep(&mut self, position: ScrollPosition) {
        self.read = position.fraction().y;
    }
    // ANCHOR_END: ScrollPosition
}

#[dukui::preview]
fn scroll_picture() -> App {
    shown(Steps::default, 240.0, 190.0)
}

#[test]
fn a_step_is_added_after_the_last() {
    let mut app = TestApp::showing(Steps::default());
    app.click(Role::Button, "Add step");
    app.expect(Role::Label, "Step 13");
}
