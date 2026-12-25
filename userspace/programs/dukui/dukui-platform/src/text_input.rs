// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text input: what an app tells the input method about the field that
//! has the focus, and what the input method tells the app to type
//! (section 14.6 of the design).
//!
//! The app hands the platform a [`TextInputState`] for a window while one
//! of its text controls has the focus ([`crate::Platform::set_text_input`])
//! and takes it away when none has. The input method (an on-screen
//! keyboard, a password manager, a Chinese, Japanese or Korean input
//! method) answers as [`TextInputEvent`]s, which reach the app as
//! [`crate::Event::TextInput`]. The shapes follow `text-input-v3`, whose
//! byte offsets they keep, so that the Wayland platform passes them on as
//! they are.

use std::ops::Range;

use crate::Rect;

/// The most bytes of text around the caret that `text-input-v3` carries
/// (`set_surrounding_text`).
pub const SURROUNDING_MOST: usize = 4000;

/// What a field is for, which decides the layout an on-screen keyboard
/// shows and what a password manager offers (`text-input-v3`'s content
/// purposes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ContentPurpose {
    /// Any text, with every character allowed.
    #[default]
    Normal,
    /// Letters only.
    Alpha,
    /// Digits only.
    Digits,
    /// A number, with its decimal separator and sign.
    Number,
    /// A phone number.
    Phone,
    /// A web address.
    Url,
    /// An email address.
    Email,
    /// The name of a person.
    Name,
    /// A password, which hides what is typed.
    Password,
    /// A numeric password.
    Pin,
    /// A date.
    Date,
    /// A time of day.
    Time,
    /// A date and a time.
    Datetime,
    /// Input for a terminal.
    Terminal,
}

/// How the input method is to treat a field, beside its purpose
/// (`text-input-v3`'s content hints).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ContentHints {
    /// Suggest completions of the word being typed.
    pub completion: bool,
    /// Suggest corrections of words.
    pub spellcheck: bool,
    /// Switch to capital letters at the start of a sentence.
    pub auto_capitalization: bool,
    /// Prefer lowercase letters.
    pub lowercase: bool,
    /// Prefer uppercase letters.
    pub uppercase: bool,
    /// Prefer the casing of titles and headings.
    pub titlecase: bool,
    /// The characters are hidden as they are typed.
    pub hidden_text: bool,
    /// What is typed is not to be stored, as in a history of words.
    pub sensitive_data: bool,
    /// Only Latin characters are entered.
    pub latin: bool,
    /// The field takes more than one line.
    pub multiline: bool,
}

/// The focused field as the input method is told of it. The platform
/// sends it when it changes, and only then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextInputState {
    /// The text around the caret, without the composition: at most
    /// [`SURROUNDING_MOST`] bytes of it ([`around_caret`]), which the
    /// platform sends as it is. It is empty for a field whose hints
    /// include `hidden_text` or `sensitive_data`, whose text the input
    /// method is never told.
    pub surrounding: String,
    /// The selection in `surrounding`, in bytes on character boundaries:
    /// its start is the anchor and its end the caret, so the start is
    /// after the end for a selection made leftward. An empty range is
    /// the caret alone.
    pub cursor: Range<usize>,
    /// What the field is for.
    pub purpose: ContentPurpose,
    /// How the input method is to treat it.
    pub hints: ContentHints,
    /// Where the caret is in the window, for the input method's window
    /// to stay clear of: in surface-local coordinates, as
    /// `set_cursor_rectangle` takes them. These are the window's points,
    /// the unit of its size in [`crate::Event::Configure`]: the person's
    /// text size is in them, and the window's scale is not.
    pub caret: Rect,
}

impl ContentHints {
    /// Whether the field's text is a secret the input method is never
    /// told: its hints include `hidden_text` or `sensitive_data`.
    #[must_use]
    pub fn is_secret(self) -> bool {
        self.hidden_text || self.sensitive_data
    }
}

/// The part of `text` the input method is told of, and the selection
/// `cursor` in that part (its start the anchor, its end the caret): at
/// most [`SURROUNDING_MOST`] bytes around the caret, cut between
/// characters, and as many as there are when the caret is near an end. A
/// selection that reaches past the part is cut to it, and an offset
/// inside a character is brought to the character's start.
#[must_use]
pub fn around_caret(text: &str, cursor: &Range<usize>) -> (Range<usize>, Range<usize>) {
    let caret = text.floor_char_boundary(cursor.end);
    let centered = caret.saturating_sub(SURROUNDING_MOST / 2);
    let from = text.ceil_char_boundary(centered.min(text.len().saturating_sub(SURROUNDING_MOST)));
    let to = text.floor_char_boundary(text.len().min(from + SURROUNDING_MOST));
    let within = |offset: usize| text.floor_char_boundary(offset).clamp(from, to) - from;
    (from..to, within(cursor.start)..within(cursor.end))
}

/// What the input method asks of the focused field, as one `done` of
/// `text-input-v3` gives it: first a deletion, then a commit, then a
/// composition, in the order the protocol has them applied.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextInputEvent {
    /// The text under composition, which shows underlined at the caret
    /// and is not part of the field's text until it is committed. It
    /// replaces the composition shown before; an empty `text` ends the
    /// composition.
    Compose {
        /// What is being composed.
        text: String,
        /// The part of `text`, in bytes, that the input method has the
        /// caret or its selection in: none when it shows no caret.
        cursor: Option<Range<usize>>,
    },
    /// Text to insert at the caret, in place of the composition if there
    /// is one.
    Commit(String),
    /// Text around the caret to delete, as lengths in bytes: `before` it
    /// and `after` it, the selection left out.
    DeleteAround {
        /// How many bytes before the caret.
        before: usize,
        /// How many bytes after it.
        after: usize,
    },
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::{SURROUNDING_MOST, around_caret};

    #[test]
    fn text_that_fits_is_told_whole_with_the_selection_in_it() {
        assert_eq!(around_caret("héllo wörld", &(1..6)), (0..13, 1..6));
    }

    #[test]
    fn text_beyond_the_limit_is_cut_around_the_caret_between_characters() {
        let text = "é".repeat(5000);
        let (part, cursor) = around_caret(&text, &(6000..6000));
        assert!(part.len() <= SURROUNDING_MOST && part.len() >= SURROUNDING_MOST - 1);
        assert!(text.is_char_boundary(part.start) && text.is_char_boundary(part.end));
        assert_eq!((part.start + cursor.end, cursor.end), (6000, 2000));
    }

    #[test]
    fn a_leftward_selection_keeps_its_anchor_after_its_caret_and_the_part_follows_the_caret() {
        let text = "a".repeat(9000);
        let (part, cursor) = around_caret(&text, &Range { start: 8000, end: 100 });
        assert_eq!(part, 0..SURROUNDING_MOST);
        assert_eq!(cursor, Range { start: SURROUNDING_MOST, end: 100 });
    }

    #[test]
    fn an_offset_inside_a_character_or_beyond_the_text_is_brought_to_it() {
        assert_eq!(around_caret("é", &(1..99)), (0..2, 0..2));
    }
}
