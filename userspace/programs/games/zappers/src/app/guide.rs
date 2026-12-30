// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How to play: a small window with a picture and a sentence for each thing
//! there is to know.

use dukui::Mark;
use dukui::prelude::*;

use super::scenes::{self, Lesson};

/// The width and height of a picture.
const PICTURE: (f64, f64) = (54.0, 46.0);

/// The window, which has nothing to choose.
pub(crate) struct Guide;

/// The window has no commands of its own.
#[derive(Commands)]
pub(crate) enum GuideCommand {}

impl Component for Guide {
    type Command = GuideCommand;

    fn view(&self) -> Element<GuideCommand> {
        let rows = Lesson::ALL.into_iter().enumerate().map(|(at, lesson)| {
            let (first, words) = match lesson {
                Lesson::Move => (t!("learn-move-first"), t!("learn-move")),
                Lesson::Dive => (t!("learn-dive-first"), t!("learn-dive")),
                Lesson::Catch => (t!("learn-catch-first"), t!("learn-catch")),
                Lesson::Clear => (t!("learn-clear-first"), t!("learn-clear")),
            };
            let first = format::in_words(&first);
            let from = format::in_words(&words).find(&first);
            let bold = from.map(|from| from..from + first.len());
            row![
                scenes::lesson(lesson)
                    .width(Length::Fixed(PICTURE.0))
                    .height(Length::Fixed(PICTURE.1)),
                text(words).marked(bold, Mark::Strong).width(Length::Fill),
            ]
            .spacing(14.0)
            .align(Align::Center)
            .key(at)
        });
        let content = col![text(t!("learn-title")).title(), col(rows).spacing(11.0)];
        scroll(content.spacing(14.0)).around(Inset::page()).window_title(t!("learn-window"))
    }

    fn run(&mut self, command: GuideCommand, _: &mut Cx<Guide>) {
        match command {}
    }
}
