// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window says over a part of its screen where the cursor is not: before
//! it pastes a text that an AI client put on the clipboard (ADR 1271), and why
//! it has a frame of its own once it lay in an app's window (ADR 1476).
//!
//! What is pasted here can run, and the person who pastes thinks of what they
//! copied last. So the first paste of such a text only says whose it is, and the
//! text is pasted when the person pastes again while that shows. Any other key
//! puts it away.

use std::time::{Duration, Instant};

use wayland_client::backend::ObjectId;
use window_frame::{Canvas, Colour, Rect};
use window_protocols::pane_terminal::Why;

use crate::label;
use crate::paint::{self, Scale};
use crate::text::Letters;

/// How long the words show before a paste counts as an answer to them: a key
/// that was pressed twice in a hurry is none.
const SEEN_AFTER: Duration = Duration::from_millis(500);

/// What the person does about a text of a client's.
const PASTE: &str = "Paste again to use it. Esc puts this away.";

/// What becomes of a terminal that no app shows any more.
const GOES_ON: &str = "What runs here goes on. Esc puts this away.";

const GROUND: Colour = Colour::rgb(0x10_1B2B);
const EDGE: Colour = Colour::rgb(0xFF_D166);
const WORDS: Colour = Colour::WHITE;
const QUIETER: Colour = Colour::rgb(0xD5_E2F2);

/// What a window says.
#[derive(Debug)]
pub struct Notice {
    /// The clipboard's text that it is about, if it is about one.
    of: Option<ObjectId>,
    what: String,
    /// What comes of it, or what the person does about it.
    then: &'static str,
    since: Instant,
    /// Whether it lies over the first lines of the screen, and not the last.
    pub above: bool,
    /// Whether a screen reader is still to say it.
    unsaid: bool,
}

/// What a paste is, of a text that a client put on the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paste {
    /// The first: the person is to be told whose text it is.
    First,
    /// One too soon after the words showed.
    TooSoon,
    /// The one that means it.
    Meant,
}

impl Notice {
    /// The words for the clipboard's text `of`, which the client called
    /// `client` put there, from `now` on.
    pub fn new(of: ObjectId, client: &str, now: Instant) -> Notice {
        let client = label::shown(client);
        let mut whose = "Copied by an AI client".to_owned();
        if !client.trim().is_empty() {
            whose = format!("{whose}: {client}");
        }
        Notice::of(Some(of), (whose, PASTE), now)
    }

    /// The words for a terminal that lay in the window of an app and does no
    /// more, from `now` on. They do not say which app, whose name is its own
    /// to choose. One that the person took out of there needs none.
    pub fn left(why: Why, now: Instant) -> Option<Notice> {
        let what = match why {
            Why::Closed => "This terminal was in the window of an app, which let go of it",
            Why::NotAllowed => "This terminal was in the window of an app that may not show it",
            Why::OwnWindow => return None,
        };
        Some(Notice::of(None, (what.to_owned(), GOES_ON), now))
    }

    fn of(of: Option<ObjectId>, (what, then): (String, &'static str), since: Instant) -> Notice {
        Notice { of, what, then, since, above: false, unsaid: true }
    }

    /// What a paste of the clipboard's text `of` is at `now`.
    pub fn paste(&self, of: &ObjectId, now: Instant) -> Paste {
        if self.of.as_ref() != Some(of) {
            Paste::First
        } else if now.saturating_duration_since(self.since) < SEEN_AFTER {
            Paste::TooSoon
        } else {
            Paste::Meant
        }
    }

    /// The words for a screen reader, once.
    pub fn say(&mut self) -> Option<String> {
        std::mem::take(&mut self.unsaid).then(|| format!("{}. {}", self.what, self.then))
    }

    /// Where it lies in a window of `size` pixels whose screen starts at
    /// `top`: at the end of it that the cursor is not at.
    pub fn area(
        &self,
        letters: &mut dyn Letters,
        scale: Scale,
        size: (i32, i32),
        top: i32,
    ) -> Rect {
        let lines = 2 * letters.cell(scale.of(paint::NAME)).height;
        let high = (lines + 2 * scale.px(paint::ABOVE)).min(size.1 - top).max(0);
        Rect::new(0, if self.above { top } else { size.1 - high }, size.0, high)
    }

    /// Draws it in `area`.
    pub fn draw(
        &self,
        canvas: &mut Canvas<'_>,
        letters: &mut dyn Letters,
        scale: Scale,
        area: Rect,
    ) {
        canvas.fill(area, GROUND);
        let line = scale.px(2).max(1);
        let edge = if self.above { area.y + area.h - line } else { area.y };
        canvas.fill(Rect::new(area.x, edge, area.w, line), EDGE);
        let size = scale.of(paint::NAME);
        let cell = letters.cell(size);
        let left = scale.px(paint::BESIDE);
        let room = area.w - 2 * left;
        if room <= 0 {
            return;
        }
        let mut line = area.y + scale.px(paint::ABOVE) + cell.baseline;
        for (words, colour) in [(&*self.what, WORDS), (self.then, QUIETER)] {
            letters.name(canvas, (area.x + left, line), room, words, size, colour);
            line += cell.height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_is_meant_once_the_words_were_there_to_read() {
        let now = Instant::now();
        let notice = Notice::new(ObjectId::null(), "Assistant", now);
        assert_eq!(notice.paste(&ObjectId::null(), now), Paste::TooSoon);
        assert_eq!(notice.paste(&ObjectId::null(), now + SEEN_AFTER), Paste::Meant);
    }

    #[test]
    fn the_words_name_the_client_and_a_reader_says_them_once() {
        let mut notice = Notice::new(ObjectId::null(), "Assis\x1btant\n", Instant::now());
        let said = notice.say().unwrap();
        assert!(said.starts_with("Copied by an AI client: Assistant. "));
        assert!(said.ends_with(PASTE));
        assert_eq!(notice.say(), None);
        // One whose name did not come is an AI client all the same.
        let nameless = Notice::new(ObjectId::null(), " ", Instant::now());
        assert_eq!(nameless.what, "Copied by an AI client");
    }

    #[test]
    fn a_terminal_that_an_app_let_go_of_says_so_and_no_paste_answers_that() {
        let now = Instant::now();
        let mut left = Notice::left(Why::Closed, now).unwrap();
        assert_eq!(left.paste(&ObjectId::null(), now + SEEN_AFTER), Paste::First);
        let said = left.say().unwrap();
        assert!(said.ends_with(GOES_ON));
        assert!(Notice::left(Why::NotAllowed, now).is_some_and(|other| other.what != left.what));
        assert!(Notice::left(Why::OwnWindow, now).is_none());
    }
}
