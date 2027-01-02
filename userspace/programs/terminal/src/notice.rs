// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window says before it pastes a text that an AI client put on the
//! clipboard (ADR 1271).
//!
//! What is pasted here can run, and the person who pastes thinks of what they
//! copied last. So the first paste of such a text only says whose it is, over a
//! part of the screen where the cursor is not, and the text is pasted when the
//! person pastes again while that shows. Any other key puts it away.

use std::time::{Duration, Instant};

use wayland_client::backend::ObjectId;
use window_frame::{Canvas, Colour, Rect};

use crate::label;
use crate::paint::{self, Scale};
use crate::text::Letters;

/// How long the words show before a paste counts as an answer to them: a key
/// that was pressed twice in a hurry is none.
const SEEN_AFTER: Duration = Duration::from_millis(500);

/// What the person does about it.
const HOW: &str = "Paste again to use it. Esc puts this away.";

const GROUND: Colour = Colour::rgb(0x10_1B2B);
const EDGE: Colour = Colour::rgb(0xFF_D166);
const WORDS: Colour = Colour::WHITE;
const QUIETER: Colour = Colour::rgb(0xD5_E2F2);

/// Whose text the clipboard holds, as a window says it.
#[derive(Debug)]
pub struct Notice {
    /// The clipboard's text that it is about.
    of: ObjectId,
    whose: String,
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
        Notice { of, whose, since: now, above: false, unsaid: true }
    }

    /// What a paste of the clipboard's text `of` is at `now`.
    pub fn paste(&self, of: &ObjectId, now: Instant) -> Paste {
        if self.of != *of {
            Paste::First
        } else if now.saturating_duration_since(self.since) < SEEN_AFTER {
            Paste::TooSoon
        } else {
            Paste::Meant
        }
    }

    /// The words for a screen reader, once.
    pub fn say(&mut self) -> Option<String> {
        std::mem::take(&mut self.unsaid).then(|| format!("{}. {HOW}", self.whose))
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
        for (words, colour) in [(&*self.whose, WORDS), (HOW, QUIETER)] {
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
        assert!(said.ends_with(HOW));
        assert_eq!(notice.say(), None);
        // One whose name did not come is an AI client all the same.
        let nameless = Notice::new(ObjectId::null(), " ", Instant::now());
        assert_eq!(nameless.whose, "Copied by an AI client");
    }
}
