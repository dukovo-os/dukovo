// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words: what a person reads before they press a button.

use dukui::prelude::*;
use dukui::task_dialog;

struct Lens {
    wrong: bool,
}

#[derive(Commands)]
enum LensCommand {
    /// Copies the new photos.
    Import,
    /// Copies the new photos.
    Proceed,
    /// Leaves the photos on the camera.
    Later,
}

impl Lens {
    fn page(&self) -> Element<LensCommand> {
        let question = if self.wrong {
            task_dialog(t!("lens-jargon"))
                .content(t!("lens-jargon-detail"))
                .button(LensCommand::Proceed)
        } else {
            task_dialog(t!("lens-ask")).content(t!("lens-ask-detail")).button(LensCommand::Import)
        };
        text(t!("lens-connected"))
            .into_element()
            .padding(Space::Margin)
            .dialog(Some(question.on_cancel(LensCommand::Later)))
    }
}

impl Component for Lens {
    type Command = LensCommand;

    fn view(&self) -> Element<LensCommand> {
        self.page().window_title(t!("lens-window"))
    }

    fn run(&mut self, _command: LensCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.words").window(move || Window::new(Lens { wrong }).size(420.0, 190.0))
}

#[dukui::preview]
pub(super) fn words_right() -> App {
    picture(false)
}

#[dukui::preview]
fn words_wrong() -> App {
    picture(true)
}
