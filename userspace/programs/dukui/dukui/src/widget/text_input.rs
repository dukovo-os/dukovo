// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a focused text control tells the input method, the on-screen
//! keyboard and the password manager (section 14.6 of the design): the
//! text around its caret, the selection in it, what the control holds and
//! how to treat it, and where the caret is. The window host hands it to
//! the platform after each frame that changed it, as `text-input-v3`'s
//! surrounding text, content type and cursor rectangle.
//!
//! A secret field, a password or a code sent to the person, keeps its
//! text from the input method: the platform is told none of it, and the
//! state overwrites its own copy as it goes.

use std::fmt;
use std::mem;
use std::ops::Range;

use dukui_platform::{SURROUNDING_MOST, around_caret};
use dukui_text::edit::{Editing, Source};

use crate::Secret;
use crate::layout::{Point, Rect};

/// The most bytes a letter has.
const LETTER: usize = 4;

/// Says what a field holds, which decides the on-screen keyboard's layout, what autofill and the
/// password manager offer, and the defaults of capitals and correction (section 14.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Content {
    /// Prose: a title, a subject, a comment.
    #[default]
    Text,
    /// A person's name.
    PersonName,
    /// An organization's name.
    Organization,
    /// An email address.
    Email,
    /// A telephone number.
    Phone,
    /// A web address.
    Url,
    /// A postal address.
    Address,
    /// A postal code.
    PostalCode,
    /// The name an account signs in with.
    Username,
    /// A password the person signs in with.
    Password,
    /// A password the person makes for a new account.
    NewPassword,
    /// A code sent to the person.
    OneTimeCode,
    /// A search.
    Search,
}

/// Says where the on-screen keyboard starts with a capital.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Capitalize {
    /// Never.
    None,
    /// At each sentence's start.
    #[default]
    Sentences,
    /// At each word's start.
    Words,
    /// Every letter.
    Characters,
}

/// Says what the on-screen keyboard's Enter key reads for a field that submits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SubmitLabel {
    /// The keyboard's own.
    #[default]
    Return,
    /// Go.
    Go,
    /// Search.
    Search,
    /// Send.
    Send,
    /// Next.
    Next,
    /// Done.
    Done,
}

impl Content {
    /// The capitals this content starts with, which `.capitalize(..)`
    /// changes.
    #[must_use]
    pub fn capitalize(self) -> Capitalize {
        match self {
            Content::Text => Capitalize::Sentences,
            Content::PersonName | Content::Organization | Content::Address => Capitalize::Words,
            _ => Capitalize::None,
        }
    }

    /// Whether the keyboard corrects and completes words in this content,
    /// which `.autocorrect(..)` changes.
    #[must_use]
    pub fn autocorrect(self) -> bool {
        matches!(self, Content::Text | Content::Search | Content::Address)
    }

    /// Whether it holds a secret, which the input method hides and keeps
    /// out of its history.
    #[must_use]
    pub fn is_secret(self) -> bool {
        matches!(self, Content::Password | Content::NewPassword | Content::OneTimeCode)
    }
}

/// What the focused text control tells the input method.
#[derive(Clone, PartialEq)]
pub(crate) struct TextInputState {
    /// The paragraph that holds the caret, without the composition: at
    /// most `dukui_platform::SURROUNDING_MOST` bytes of it around the
    /// caret, all the input method is told of. A secret field's is
    /// overwritten when the state is dropped, and never sent.
    pub(crate) surrounding: String,
    /// The selection in it, in bytes: its start is the anchor and its end
    /// the caret, so the start is after the end for a selection made
    /// leftward.
    pub(crate) cursor: Range<usize>,
    pub(crate) content: Content,
    pub(crate) capitalize: Capitalize,
    pub(crate) autocorrect: bool,
    pub(crate) submit: SubmitLabel,
    /// Whether Enter puts a line break in.
    pub(crate) multiline: bool,
    /// Whether the control shows text the input method composes, which it
    /// lets go when the app gives it another value.
    pub(crate) composing: bool,
    /// The caret, from the widget's top-left corner, in logical pixels.
    pub(crate) caret: Rect,
}

impl TextInputState {
    /// The state of a control that edits `source` with `editing`, holding
    /// `content`, its caret at `caret` from its top-left corner: the
    /// paragraph of the primary cursor, cut around it as the platform
    /// sends it (`dukui_platform::around_caret`), and the part of the
    /// primary selection in that.
    pub(crate) fn of(
        editing: &Editing,
        source: &dyn Source,
        content: Content,
        caret: Rect,
    ) -> TextInputState {
        let selection = editing.selections()[0];
        let head = selection.head.min(source.len());
        let paragraph = source.paragraph(head);
        // Only what may be told of is read, so that a key typed in a line
        // of megabytes copies none of it, and only what is told of is kept.
        let near = source.floor_char(head.saturating_sub(SURROUNDING_MOST)).max(paragraph.start)
            ..source.floor_char(head + SURROUNDING_MOST + LETTER).min(paragraph.end);
        let local = |offset: usize| offset.clamp(near.start, near.end) - near.start;
        let cursor = local(selection.anchor)..local(head);
        let text = source.slice(near.clone());
        let (part, cursor) = around_caret(&text, &cursor);
        TextInputState {
            surrounding: text[part].to_owned(),
            cursor,
            content,
            capitalize: content.capitalize(),
            autocorrect: content.autocorrect(),
            submit: SubmitLabel::Return,
            multiline: false,
            composing: editing.composition().is_some(),
            caret,
        }
    }

    /// The platform's state, for a widget whose top-left corner is at
    /// `origin` in the window, at `text_size` points to the logical pixel.
    /// The caret goes in the window's points, which are the surface
    /// coordinates `text-input-v3` takes: the text size is in them, and
    /// the window's scale is not. A secret field is told with no text,
    /// as `text-input-v3` lets a client that does not say its text send
    /// none.
    pub(crate) fn platform(&self, origin: Point, text_size: f64) -> dukui_platform::TextInputState {
        use dukui_platform::{ContentHints, ContentPurpose};

        let purpose = match self.content {
            Content::PersonName | Content::Organization => ContentPurpose::Name,
            Content::Email => ContentPurpose::Email,
            Content::Phone => ContentPurpose::Phone,
            Content::Url => ContentPurpose::Url,
            Content::Password | Content::NewPassword => ContentPurpose::Password,
            Content::OneTimeCode => ContentPurpose::Digits,
            _ => ContentPurpose::Normal,
        };
        let secret = self.content.is_secret();
        let hints = ContentHints {
            completion: self.autocorrect && !secret,
            spellcheck: self.autocorrect && !secret,
            auto_capitalization: self.capitalize == Capitalize::Sentences,
            lowercase: matches!(self.content, Content::Email | Content::Url | Content::Username),
            uppercase: self.capitalize == Capitalize::Characters,
            titlecase: self.capitalize == Capitalize::Words,
            hidden_text: matches!(self.content, Content::Password | Content::NewPassword),
            sensitive_data: secret,
            latin: matches!(self.content, Content::Email | Content::Url | Content::Username),
            multiline: self.multiline,
        };
        let (surrounding, cursor) = if secret {
            (String::new(), 0..0)
        } else {
            (self.surrounding.clone(), self.cursor.clone())
        };
        let at = Point::new(origin.x + self.caret.left(), origin.y + self.caret.top());
        let caret = caret_points(Rect::new(at, self.caret.size), text_size);
        dukui_platform::TextInputState { surrounding, cursor, purpose, hints, caret }
    }
}

/// The text cursor `caret`, in logical pixels of the window, in the
/// window's points, which the person's text size is in: at least a point
/// wide and high, as a cursor is a line with no width. The text input's
/// state and the magnifier's spot (`host/spots.rs`) both take it from
/// here, so that they agree.
pub(crate) fn caret_points(caret: Rect, text_size: f64) -> dukui_platform::Rect {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place inside a window, which is no larger than a picture and not negative"
    )]
    let points = |logical: f64| (logical * text_size).round().max(0.0) as u32;
    dukui_platform::Rect {
        x: points(caret.left()),
        y: points(caret.top()),
        width: points(caret.width()).max(1),
        height: points(caret.height()).max(1),
    }
}

impl Drop for TextInputState {
    /// Overwrites a secret field's text, as a [`Secret`] does its own.
    fn drop(&mut self) {
        if self.content.is_secret() {
            drop(Secret::new(mem::take(&mut self.surrounding)));
        }
    }
}

impl fmt::Debug for TextInputState {
    /// Shows a secret field's text as hidden.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let surrounding: &dyn fmt::Debug =
            if self.content.is_secret() { &"(hidden)" } else { &self.surrounding };
        f.debug_struct("TextInputState")
            .field("surrounding", surrounding)
            .field("cursor", &self.cursor)
            .field("content", &self.content)
            .field("capitalize", &self.capitalize)
            .field("autocorrect", &self.autocorrect)
            .field("submit", &self.submit)
            .field("multiline", &self.multiline)
            .field("composing", &self.composing)
            .field("caret", &self.caret)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use dukui_platform::SURROUNDING_MOST;
    use dukui_text::edit::{Editing, Selection};

    use super::{Content, TextInputState};
    use crate::layout::{Point, Rect};

    /// The state of a control holding `content`, with `text` and the
    /// selection from `anchor` to `head`.
    fn state(text: &str, anchor: usize, head: usize, content: Content) -> TextInputState {
        let mut editing = Editing::default();
        editing.select(vec![Selection::new(anchor, head)], &text);
        TextInputState::of(&editing, &text, content, Rect::default())
    }

    #[test]
    fn a_selection_made_leftward_is_told_with_its_anchor_first_and_its_caret_last() {
        let state = state("one two", 7, 4, Content::Text);
        let leftward = Range { start: 7, end: 4 };
        assert_eq!(state.cursor, leftward);
        assert_eq!(state.platform(Point::new(0.0, 0.0), 1.0).cursor, leftward);
    }

    #[test]
    fn a_long_paragraph_is_kept_only_around_the_caret() {
        let text = format!("{}\n{}", "a".repeat(10), "b".repeat(100_000));
        let caret = 11 + 60_000;
        let state = state(&text, caret, caret, Content::Text);
        assert_eq!(state.surrounding.len(), SURROUNDING_MOST);
        assert_eq!(state.cursor, SURROUNDING_MOST / 2..SURROUNDING_MOST / 2);
    }

    #[test]
    fn what_is_told_of_a_long_paragraph_is_what_the_whole_of_it_gives() {
        let text = "日本 ".repeat(5_000);
        for caret in [0, 7, 1_000, 2_002, 20_006, 33_999, 34_993, 35_000] {
            for anchor in [0, caret, 34_000] {
                let state = state(&text, anchor, caret, Content::Text);
                // The selection is held to whole letters.
                let whole = |at: usize| text.floor_char_boundary(at);
                let (part, cursor) =
                    dukui_platform::around_caret(&text, &(whole(anchor)..whole(caret)));
                assert_eq!(state.surrounding, text[part], "{caret}");
                assert_eq!(state.cursor, cursor, "{anchor} to {caret}");
            }
        }
    }

    #[test]
    fn a_secret_field_tells_the_platform_none_of_its_text() {
        for content in [Content::Password, Content::NewPassword, Content::OneTimeCode] {
            let state = state("hunter2", 0, 7, content);
            let told = state.platform(Point::new(0.0, 0.0), 1.0);
            assert_eq!((told.surrounding.as_str(), told.cursor), ("", 0..0));
            assert!(!format!("{state:?}").contains("hunter2"));
        }
    }
}
