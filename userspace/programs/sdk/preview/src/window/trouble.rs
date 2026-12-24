// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong: the compiler's words below the last picture, and why an
//! app does not run.

use std::iter;

use app_watch::alive::Ended;
use dukui::layout::Edge;
use dukui::prelude::*;
use window_parts::ground::ground;

use super::Window;
use super::command::PreviewCommand;
use super::editor::Spot;
use super::status::path;
use crate::session::screen::{Starts, Trouble};

/// How high the compiler's words are at most, below the picture, and how
/// much of a low window they take.
const SAID: f64 = 180.0;
const SAID_SHARE: f64 = 0.25;
/// How many errors are shown. The person mends the first, and the next
/// build says what is left.
const SHOWN_MOST: usize = 5;

impl<S: Starts + 'static> Window<S> {
    /// The bar above the picture that says what is wrong, if anything is.
    pub(super) fn trouble_bar(&self) -> Option<Element<PreviewCommand>> {
        let session = &self.session;
        let wrong = &session.builds().wrong;
        if let Some(first) = wrong.first() {
            let has_picture = session.screen().scene().is_some();
            let count = wrong.len();
            let place = first.file.as_ref().map(|file| path(session.short(file)));
            let words = match (place, has_picture) {
                (Some(file), true) => {
                    t!("trouble-errors-stays", count = count, file = file, line = first.line)
                }
                (Some(file), false) => {
                    t!("trouble-errors", count = count, file = file, line = first.line)
                }
                (None, _) => t!("trouble-errors-nowhere", count = count),
            };
            let bar = info_bar(InfoKind::Error, words);
            return Some(match first.file {
                Some(_) => bar.command(PreviewCommand::OpenInEditor).into_element(),
                None => bar.into_element(),
            });
        }
        if let Some(why) = session.unlisted() {
            let words = t!("trouble-not-listed", reason = why);
            return Some(info_bar(InfoKind::Error, words).into_element());
        }
        if let Some(missing) = session.missing() {
            let words = t!("trouble-no-such-preview", name = missing);
            return Some(info_bar(InfoKind::Warning, words).into_element());
        }
        let words = match session.screen().trouble()? {
            Trouble::NotStarted(why) => t!("trouble-not-started", reason = why.as_str()),
            Trouble::Ended(ended) => t!("trouble-ended", how = ended.how.as_str()),
            Trouble::Closed => t!("trouble-closed"),
            Trouble::Silent => t!("trouble-silent"),
        };
        Some(info_bar(InfoKind::Error, words).command(PreviewCommand::StartAgain).into_element())
    }

    /// What the compiler said, or the app that ended, below the picture in a
    /// window with `room`.
    pub(super) fn compiler_said(&self, room: Room) -> Option<Element<PreviewCommand>> {
        let session = &self.session;
        let wrong = &session.builds().wrong;
        // Code and what points into it run left to right in every language.
        let code = |words: &str| text(Text::data(words)).mono();
        let content = if !wrong.is_empty() {
            col(wrong.iter().take(SHOWN_MOST).map(|problem| {
                let rendered = problem.rendered.trim_end();
                let first = rendered.find('\n').unwrap_or(rendered.len());
                let words = code(rendered)
                    .marked(iter::once(0..first), dukui::Mark::Strong)
                    .keep_direction();
                let Some(file) = &problem.file else { return words };
                let spot = Spot::new(file, problem.line, problem.column);
                card(words).on_activate(PreviewCommand::ShowCode(spot)).into_element()
            }))
        } else if let Some(Trouble::Ended(Ended { said, .. })) = session.screen().trouble() {
            code(&said.join("\n")).keep_direction()
        } else {
            return None;
        };
        let content = scroll(content.spacing(Space::Related).padding(Space::Margin));
        let shown = content.width(Length::Fill).max_height(SAID.min(room.height() * SAID_SHARE));
        Some(ground(Token::Sunken, Some(Edge::Top), shown.accessible_name(t!("trouble-said-name"))))
    }
}
