// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Questions and undo: a question whose buttons say what happens.

use dukui::prelude::*;
use dukui::task_dialog;

struct Shoebox {
    wrong: bool,
}

#[derive(Commands)]
enum ShoeboxCommand {
    /// Deletes the album.
    #[command(destructive)]
    DeleteAlbum,
    /// Deletes the album.
    Yes,
    /// Keeps the album.
    No,
    /// Keeps the album.
    Keep,
}

impl Shoebox {
    fn page(&self) -> Element<ShoeboxCommand> {
        let question = if self.wrong {
            task_dialog(t!("shoebox-sure")).button(ShoeboxCommand::Yes).button(ShoeboxCommand::No)
        } else {
            task_dialog(t!("shoebox-ask"))
                .content(t!("shoebox-ask-detail"))
                .button(ShoeboxCommand::DeleteAlbum)
        };
        text(t!("shoebox-album"))
            .into_element()
            .padding(Space::Margin)
            .dialog(Some(question.on_cancel(ShoeboxCommand::Keep)))
    }
}

impl Component for Shoebox {
    type Command = ShoeboxCommand;

    fn view(&self) -> Element<ShoeboxCommand> {
        self.page().window_title(t!("shoebox-window"))
    }

    fn run(&mut self, _command: ShoeboxCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.questions")
        .window(move || Window::new(Shoebox { wrong }).size(420.0, 180.0))
}

#[dukui::preview]
pub(super) fn questions_right() -> App {
    picture(false)
}

#[dukui::preview]
fn questions_wrong() -> App {
    picture(true)
}

struct Notes {
    asking: bool,
}

#[derive(Commands)]
enum JotCommand {
    /// Moves the chosen note to the trash.
    Trash,
    /// Puts the note back.
    #[command(internal)]
    Restore,
    /// Keeps the note.
    Keep,
}

impl Notes {
    fn page(&self) -> Element<JotCommand> {
        let question = self.asking.then(|| {
            task_dialog(t!("jot-ask")).button(JotCommand::Trash).on_cancel(JotCommand::Keep)
        });
        col![text(t!("jot-shopping")), text(t!("jot-garden")), text(t!("jot-birthday")),]
            .spacing(Space::Related)
            .padding(Space::Margin)
            .height(Length::Fill)
            .dialog(question)
    }
}

impl Component for Notes {
    type Command = JotCommand;

    fn view(&self) -> Element<JotCommand> {
        self.page().window_title(t!("jot-window"))
    }

    fn start(&self, cx: &mut Cx<Self>) {
        if !self.asking {
            cx.run_next(JotCommand::Trash);
        }
    }

    fn run(&mut self, command: JotCommand, cx: &mut Cx<Self>) {
        if let JotCommand::Trash = command {
            cx.undo(JotCommand::Restore);
            cx.offer_undo(t!("jot-moved"));
        }
    }
}

fn notes(asking: bool) -> App {
    App::new("org.example.jot").window(move || Window::new(Notes { asking }).size(420.0, 180.0))
}

#[dukui::preview]
pub(super) fn undo_right() -> App {
    notes(false)
}

#[dukui::preview]
fn undo_wrong() -> App {
    notes(true)
}
