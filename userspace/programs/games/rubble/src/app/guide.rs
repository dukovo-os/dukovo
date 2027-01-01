// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How to play: a small window with a picture and a sentence for each thing
//! there is to know.

use dukui::prelude::*;

use super::scenes::{self, Lesson};

/// The width and height of a picture.
const PICTURE: (f64, f64) = (96.0, 56.0);

/// The window, which has nothing to choose.
pub(crate) struct Guide;

/// The window has no commands of its own.
#[derive(Commands)]
pub(crate) enum GuideCommand {}

impl Component for Guide {
    type Command = GuideCommand;

    fn view(&self) -> Element<GuideCommand> {
        let rows = Lesson::ALL.into_iter().enumerate().map(|(at, lesson)| {
            let words = match lesson {
                Lesson::Steer => t!("learn-steer"),
                Lesson::Fall => t!("learn-fall"),
                Lesson::Bricks => t!("learn-bricks"),
                Lesson::Capsules => t!("learn-capsules"),
                Lesson::Build => t!("learn-build"),
            };
            row![
                scenes::lesson(lesson)
                    .width(Length::Fixed(PICTURE.0))
                    .height(Length::Fixed(PICTURE.1)),
                text(words).width(Length::Fill),
            ]
            .spacing(14.0)
            .align(Align::Center)
            .key(at)
        });
        let content = col![text(t!("learn-title")).title(), col(rows).spacing(10.0)];
        scroll(content.spacing(14.0)).around(Inset::page()).window_title(t!("learn-window"))
    }

    fn run(&mut self, command: GuideCommand, _: &mut Cx<Guide>) {
        match command {}
    }
}
