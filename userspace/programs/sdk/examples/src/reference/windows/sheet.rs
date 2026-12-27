// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window that is a dialog of another program's window.

use std::time::Duration;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::sheet;
use dukui::testing::TestApp;

struct ColorChooser {
    chosen: Option<bool>,
}

#[derive(Commands)]
#[commands(prefix = "color-chooser")]
enum ColorCommand {
    /// Gives the color to the program that asked.
    Use,
    /// Gives none.
    Cancel,
}

impl Component for ColorChooser {
    type Command = ColorCommand;

    fn view(&self) -> Element<ColorCommand> {
        // ANCHOR: sheet
        sheet(
            t!("color-chooser-title"),
            col![
                text(t!("color-chooser-asks")),
                button_row![button(ColorCommand::Cancel), button(ColorCommand::Use).primary()],
            ]
            .padding(Space::Margin),
        )
        // ANCHOR_END: sheet
    }

    fn run(&mut self, command: ColorCommand, cx: &mut Cx<Self>) {
        self.chosen = Some(matches!(command, ColorCommand::Use));
        cx.close_window();
    }
}

/// `asks` is what the window server calls the window of the program that
/// asked.
fn over(asks: &str) -> Window<ColorChooser> {
    Window::new(ColorChooser { chosen: None }).size(320.0, 110.0).over(asks)
}

#[dukui::preview]
fn sheet_picture() -> App {
    App::new("org.example.colors").window(|| over("drawing"))
}

#[test]
fn a_dialog_of_another_window_closes_with_its_answer() {
    let mut app = TestApp::new(sheet_picture());
    app.expect(Role::Dialog, "Choose a color");
    // A press at once was meant for the program that the sheet came over.
    app.advance(Duration::from_millis(500));
    app.click(Role::Button, "Use this color");
    assert_eq!(app.windows(), 0);
}
