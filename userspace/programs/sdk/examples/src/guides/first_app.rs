// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The end of "Your first app": a second kind of window.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

#[derive(Default)]
struct Toolbox;

#[derive(Commands)]
#[commands(prefix = "tool")]
enum ToolCommand {
    /// Opens the window of details.
    Details,
}

#[derive(Default)]
struct Details;

#[derive(Commands)]
#[commands(prefix = "tool-details")]
enum DetailsCommand {}

impl Component for Details {
    type Command = DetailsCommand;

    fn view(&self) -> Element<DetailsCommand> {
        text(t!("tool-about")).into_element()
    }

    fn run(&mut self, command: DetailsCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

impl Component for Toolbox {
    type Command = ToolCommand;

    fn view(&self) -> Element<ToolCommand> {
        button(ToolCommand::Details).into_element()
    }

    fn run(&mut self, command: ToolCommand, cx: &mut Cx<Self>) {
        match command {
            ToolCommand::Details => {
                // ANCHOR: open_window
                cx.open_window(Window::new(Details).min_size(320.0, 240.0).unique("details"));
                // ANCHOR_END: open_window
            }
        }
    }
}

#[test]
fn a_second_press_opens_no_second_window() {
    let mut app = TestApp::showing(Toolbox);
    app.click(Role::Button, "Details");
    app.window(0);
    app.click(Role::Button, "Details");
    assert_eq!(app.windows(), 2);
}
