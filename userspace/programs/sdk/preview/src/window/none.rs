// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that declares no previews: the app as it starts, and how a
//! preview of it is written.

use dukui::layout::Edge;
use dukui::prelude::*;
use window_parts::ground::ground;

use super::Window;
use super::command::PreviewCommand;
use crate::session::screen::Starts;

/// A preview to begin with. Its names are of no app: the person puts their
/// own.
pub const EXAMPLE: &str = r#"#[dukui::preview]
fn three_notes() -> App {
    App::new("org.example.notes")
        .window(|| Notes::with(sample(3)))
}
"#;

impl<S: Starts + 'static> Window<S> {
    /// Whether the app has no previews.
    pub(super) fn is_without_previews(&self) -> bool {
        self.session.previews().is_some_and(<[_]>::is_empty)
    }

    /// The app itself, alive, and below it how to declare a preview.
    pub(super) fn no_previews(&self) -> Element<PreviewCommand> {
        let example = text(Text::data(EXAMPLE.trim_end())).mono().keep_direction();
        let foot = row![
            link(PreviewCommand::ReadMore),
            spacer(),
            button(PreviewCommand::CopyExample).primary(),
        ];
        let words = col![
            text(t!("none-title")).heading(),
            text(t!("none-words")),
            card(example),
            foot.align(Align::Center),
        ];
        let words = words.spacing(Space::Related).padding(Space::Margin);
        col![
            self.trouble_bar(),
            self.stage().height(Length::Fill),
            self.compiler_said(),
            ground(Token::Pane, Some(Edge::Top), words),
        ]
        .spacing(0.0)
    }
}
