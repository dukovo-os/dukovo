// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Commands and menus: the few commands that show, and the rest in a menu.

use dukui::command_bar;
use dukui::prelude::*;

struct Darkroom {
    wrong: bool,
}

#[derive(Commands)]
enum DarkroomCommand {
    /// Imports photos.
    #[command(icon = "list-add")]
    Import,
    /// Shares the selected photo.
    #[command(icon = "share")]
    Share,
    /// Prints the selected photo.
    Print,
    /// Exports the selected photo.
    Export,
    /// Copies the selected photo.
    Duplicate,
    /// Renames the selected photo.
    Rename,
    /// Moves the selected photo to the trash.
    #[command(destructive, icon = "edit-delete")]
    Trash,
}

impl Darkroom {
    fn page(&self) -> Element<DarkroomCommand> {
        let bar = if self.wrong {
            wrap![
                button(DarkroomCommand::Import).primary(),
                button(DarkroomCommand::Share).primary(),
                button(DarkroomCommand::Print),
                button(DarkroomCommand::Export),
                button(DarkroomCommand::Duplicate),
                button(DarkroomCommand::Rename),
                button(DarkroomCommand::Trash),
            ]
            .spacing(Space::Tight)
            .padding(Space::Related)
        } else {
            command_bar![
                item(DarkroomCommand::Import).keep_visible(),
                item(DarkroomCommand::Share).keep_visible(),
                separator(),
                item(DarkroomCommand::Print),
                item(DarkroomCommand::Export),
                item(DarkroomCommand::Duplicate),
                item(DarkroomCommand::Rename),
                item(DarkroomCommand::Trash),
            ]
            .into_element()
        };
        col![
            bar,
            col![text(t!("darkroom-name")).group_header(), text(t!("darkroom-detail")).caption(),]
                .spacing(Space::Label)
                .padding(Space::Margin),
        ]
    }
}

impl Component for Darkroom {
    type Command = DarkroomCommand;

    fn view(&self) -> Element<DarkroomCommand> {
        self.page().window_title(t!("darkroom-window"))
    }

    fn run(&mut self, _command: DarkroomCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.commands")
        .window(move || Window::new(Darkroom { wrong }).size(360.0, 160.0))
}

#[dukui::preview]
pub(super) fn commands_right() -> App {
    picture(false)
}

#[dukui::preview]
fn commands_wrong() -> App {
    picture(true)
}
