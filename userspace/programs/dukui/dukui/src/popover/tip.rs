// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.teaching_tip(shown, teaching_tip(title, words))`: a hint in a bubble
//! that points at its element (section 12).
//!
//! It is a popover that leaves the keyboard where it is, on a tinted
//! ground. Tab goes into it after its element, F6 moves to it, and Escape
//! in it sends what its dismiss button sends. A window shows one at a time,
//! the first in the view; the screen reader hears it politely, with its
//! element's name, as it appears. When a tip does not show, see whether an
//! earlier element has one and whether it has `.dismiss`.

use std::marker::PhantomData;

use dukui_tokens::Token;

use super::Popover;
use crate::element::{Element, IntoElement};
use crate::layout::{Space, row, spacer};
use crate::text::Text;
use crate::{Commands, Uses, button, col, link, log, text};

/// The widest the words of a tip are, in logical pixels.
const WIDTH: f64 = 260.0;

/// A hint for `.teaching_tip`, as [`teaching_tip`] makes it. `C` is the
/// commands of the component whose view shows it.
pub struct TeachingTip<C> {
    title: Text,
    words: Text,
    action: Option<Element<C>>,
    dismiss: Option<Element<C>>,
    no_more: Option<Element<C>>,
    _commands: PhantomData<fn() -> C>,
}

/// A hint headed `title` that says `words`: a sentence or two. It needs
/// `.dismiss` to be shown.
pub fn teaching_tip<C>(title: impl Into<Text>, words: impl Into<Text>) -> TeachingTip<C> {
    TeachingTip {
        title: title.into(),
        words: words.into(),
        action: None,
        dismiss: None,
        no_more: None,
        _commands: PhantomData,
    }
}

impl<C> TeachingTip<C> {
    /// A button that does what the hint is about.
    #[must_use]
    pub fn action<G: Commands>(mut self, command: G) -> TeachingTip<C>
    where
        C: Uses<G>,
    {
        self.action = Some(button(command).into_element());
        self
    }

    /// The button that answers the hint, such as "Good". Its command has
    /// the app show the hint no more, and Escape in the hint sends it.
    #[must_use]
    pub fn dismiss<G: Commands>(mut self, command: G) -> TeachingTip<C>
    where
        C: Uses<G>,
    {
        self.dismiss = Some(button(command).into_element());
        self
    }

    /// The link beside the buttons that asks for no more hints at all.
    #[must_use]
    pub fn no_more<G: Commands>(mut self, command: G) -> TeachingTip<C>
    where
        C: Uses<G>,
    {
        self.no_more = Some(link(command).into_element());
        self
    }

    /// The popover that shows it, or none where nothing answers it.
    pub(crate) fn popover(self) -> Option<Popover> {
        let dismiss = self.dismiss.as_ref().and_then(|button| button.sends().cloned());
        let Some(dismiss) = dismiss else {
            log::bug(format_args!("a `teaching_tip` without `.dismiss` is not shown"));
            return None;
        };
        let mut answers = vec![spacer()];
        answers.extend([self.no_more, self.action, self.dismiss].into_iter().flatten());
        let content: Element<C> = col![
            text(self.title.clone()).group_header().color(Token::Text),
            text(self.words.clone()),
            row(answers).spacing(Space::Related),
        ]
        .max_width(WIDTH);
        let mut popover = Popover::new(content.node, dismiss);
        popover.grab = false;
        popover.edge = Token::Accent;
        popover.hint = Some((self.title, self.words));
        Some(popover)
    }
}
