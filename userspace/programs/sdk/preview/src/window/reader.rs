// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The preview, alive, and below it what the screen reader says of it,
//! thing by thing in the order it comes to them.

use dukui::layout::Edge;
use dukui::prelude::*;
use window_parts::ground::{ground, lined};

use super::Window;
use super::command::PreviewCommand;
use super::words::{Look, said};
use crate::session::reading::Line;
use crate::session::screen::Starts;

/// How wide the numbers and the words for what each thing is are, and how
/// much of a narrow window those take, so that what is said has room.
const NUMBERS: f64 = 32.0;
const KINDS: f64 = 110.0;
const KINDS_SHARE: f64 = 0.25;

impl<S: Starts + 'static> Window<S> {
    pub(super) fn reader(&self, room: Room) -> Element<PreviewCommand> {
        let kinds = KINDS.min(room.width() * KINDS_SHARE);
        let lines = list(Self::places, move |window: &Window<S>, place: &usize| {
            window.said_line(*place, kinds)
        })
        .row_name(|window: &Window<S>, place: &usize| window.line_name(*place))
        .on_activate(PreviewCommand::OpenLine)
        .empty(text(t!("reader-waits")).caption())
        .accessible_name(t!("reader-title"))
        .id("reader")
        .height(Length::Fill);
        let words = col![text(t!("reader-title")).group_header(), lines]
            .spacing(Space::Related)
            .padding(Space::Related);
        col![
            self.trouble_bar(),
            self.stage().height(Length::Fill),
            self.compiler_said(room),
            ground(Token::Pane, Some(Edge::Top), words).height(Length::Fill),
        ]
        .spacing(0.0)
    }

    fn places(&self) -> Keys<usize> {
        (0..self.lines.len()).collect()
    }

    fn line_name(&self, place: usize) -> Text {
        self.lines.get(place).map_or_else(
            || Text::data(""),
            |line| {
                let kind = line.kind.as_str();
                if line.is_unnamed {
                    t!("reader-unnamed", kind = kind)
                } else {
                    t!("reader-line", kind = kind, words = line.words.as_str())
                }
            },
        )
    }

    fn said_line(&self, place: usize, kinds: f64) -> Element<PreviewCommand> {
        let Some(Line { kind, words, is_unnamed, made }) = self.lines.get(place) else {
            return Element::empty();
        };
        let words = if *is_unnamed {
            said(t!("reader-unnamed", kind = kind.as_str()), Look::Warn)
        } else {
            text(Text::data(words)).single_line().tooltip(Text::data(words))
        };
        // Only what is to be mended says where it is made.
        let made = made.as_ref().filter(|_| *is_unnamed);
        // Where both have no room, it is the words that are cut first.
        let made = made.map(|(file, line)| self.code_link(file.as_ref(), *line).shrink_priority(1));
        let number = text(format::number(place + 1)).caption();
        let line = row![
            number.width(Length::Fixed(NUMBERS)),
            said(Text::data(kind), Look::Quiet).width(Length::Fixed(kinds)),
            words,
            made,
        ];
        lined(line.spacing(Space::Related).align(Align::Center).padding(Space::Tight))
    }
}
