// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Icons: a picture beside a word, and a picture alone.

use dukui::prelude::*;

struct Toolbelt {
    wrong: bool,
}

#[derive(Commands)]
enum WorkbenchCommand {
    /// Adds a recipe to the week.
    #[command(icon = "list-add")]
    Plan,
    /// Keeps the recipe at the top.
    #[command(icon = "pin")]
    Keep,
    /// Changes how much the recipe makes.
    #[command(icon = "preferences-system")]
    Servings,
    /// Shows the steps one at a time.
    #[command(icon = "views")]
    Cook,
}

impl Toolbelt {
    fn page(&self) -> Element<WorkbenchCommand> {
        let buttons = [
            button(WorkbenchCommand::Plan),
            button(WorkbenchCommand::Keep),
            button(WorkbenchCommand::Servings),
            button(WorkbenchCommand::Cook),
        ];
        let buttons: Vec<_> =
            buttons
                .into_iter()
                .map(|button| {
                    if self.wrong {
                        button.icon_only().into_element()
                    } else {
                        button.into_element()
                    }
                })
                .collect();
        col![
            text(t!("workbench-recipe")).group_header(),
            text(t!("workbench-about")).caption(),
            wrap(buttons).spacing(Space::Related),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }
}

impl Component for Toolbelt {
    type Command = WorkbenchCommand;

    fn view(&self) -> Element<WorkbenchCommand> {
        self.page().window_title(t!("workbench-window"))
    }

    fn run(&mut self, _command: WorkbenchCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.icons").window(move || Window::new(Toolbelt { wrong }).size(440.0, 130.0))
}

#[dukui::preview]
pub(super) fn icons_right() -> App {
    picture(false)
}

#[dukui::preview]
fn icons_wrong() -> App {
    picture(true)
}
