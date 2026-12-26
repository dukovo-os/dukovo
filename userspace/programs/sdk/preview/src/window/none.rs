// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that declares no previews: the app as it starts, and how a
//! preview of it is written.

use dukui::layout::Edge;
use dukui::prelude::*;
use window_parts::ground::ground;

use super::command::PreviewCommand;
use super::{Width, Window};
use crate::session::screen::Starts;

/// A preview to begin with. Its names are of no app: the person puts their
/// own.
pub const EXAMPLE: &str = r#"#[dukui::preview]
fn three_notes() -> App {
    App::new("org.example.notes")
        .window(|| Notes::with(sample(3)))
}
"#;

/// How wide the middle is at least where the link and the button are at its
/// two sides.
const FOOT_IN_A_LINE: f64 = 280.0;
/// How much of the window's height the words below the app take at most.
const WORDS_SHARE: f64 = 0.55;

impl<S: Starts + 'static> Window<S> {
    /// Whether the app has no previews.
    pub(super) fn is_without_previews(&self) -> bool {
        self.session.previews().is_some_and(<[_]>::is_empty)
    }

    /// The app itself, alive, and below it how to declare a preview.
    pub(super) fn no_previews(&self, room: Room) -> Element<PreviewCommand> {
        let example = text(Text::data(EXAMPLE.trim_end())).mono().keep_direction();
        let (more, copy) = (link(PreviewCommand::ReadMore), button(PreviewCommand::CopyExample));
        let foot = if self.middle_of(Width::of(room), room) < FOOT_IN_A_LINE {
            wrap![more, copy.primary()]
        } else {
            row![more, spacer(), copy.primary()].align(Align::Center)
        };
        let words =
            col![text(t!("none-title")).heading(), text(t!("none-words")), card(example), foot,];
        // The app shows above them in a low window too.
        let words = scroll(words.spacing(Space::Related).padding(Space::Margin))
            .width(Length::Fill)
            .max_height(room.height() * WORDS_SHARE);
        col![
            self.trouble_bar(),
            self.stage().height(Length::Fill),
            self.compiler_said(room),
            ground(Token::Pane, Some(Edge::Top), words),
        ]
        .spacing(0.0)
    }
}
