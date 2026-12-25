// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's input method: on while a field takes text, and never for a
//! password, whose letters it would show and may learn.

use dukui_platform::{Area, ContentPurpose, TextInputEvent};
use winit::event::Ime;
use winit::window::ImePurpose;

use crate::desk::Field;

/// How much an input method types at once at most, in bytes: a long passage
/// spoken, and no more than a field takes in a frame.
const TYPED_MOST: usize = 64 * 1024;

/// What the system is to be told of the input method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Wanted {
    /// Whether it is on now, if that changed.
    pub on: Option<bool>,
    /// What the field is for, if that changed or it goes on.
    pub purpose: Option<ImePurpose>,
    /// Where the text cursor is, in the window's pixels, if it moved.
    pub caret: Option<Area>,
}

/// The input method.
#[derive(Debug, Default)]
pub(super) struct Typing {
    on: bool,
    purpose: Option<ImePurpose>,
    caret: Option<Area>,
    /// The app shows text that is still being composed.
    composing: bool,
}

impl Typing {
    /// The field that takes what is typed is this one now.
    pub fn field(&mut self, field: Option<&Field>) -> Wanted {
        let field = field.filter(|field| !secret(field));
        let mut wanted = Wanted::default();
        if self.on != field.is_some() {
            self.on = field.is_some();
            wanted.on = Some(self.on);
            (self.purpose, self.caret) = (None, None);
        }
        let purpose = field.map(purpose);
        if self.purpose != purpose {
            (self.purpose, wanted.purpose) = (purpose, purpose);
        }
        if let Some(field) = field.filter(|field| self.caret != Some(field.caret)) {
            self.caret = Some(field.caret);
            wanted.caret = self.caret;
        }
        wanted
    }

    /// What has the input method begin anew in the same field.
    pub fn anew(&self) -> [Wanted; 2] {
        let off = Wanted { on: Some(false), ..Wanted::default() };
        [off, Wanted { on: Some(true), purpose: None, caret: self.caret }]
    }

    /// What the app is told of what the input method did.
    pub fn typed(&mut self, ime: Ime) -> Option<TextInputEvent> {
        let composed = match ime {
            Ime::Preedit(text, cursor) => (cut(&text), cursor),
            Ime::Commit(text) => {
                self.composing = false;
                let text = cut(&text);
                return (self.on && !text.is_empty()).then_some(TextInputEvent::Commit(text));
            }
            Ime::Disabled => (String::new(), None),
            Ime::Enabled => return None,
        };
        let (text, cursor) = composed;
        let composes = self.on && !text.is_empty();
        if !composes && !self.composing {
            return None;
        }
        self.composing = composes;
        let within = |at: usize| text.floor_char_boundary(at);
        let cursor = cursor.map(|(from, to)| within(from.min(to))..within(from.max(to)));
        Some(TextInputEvent::Compose { cursor, text })
    }

    /// The person pressed a pointer's button: what is being composed is
    /// given up, which is told, and the input method is to begin anew.
    pub fn interrupted(&mut self) -> Option<TextInputEvent> {
        let composing = std::mem::take(&mut self.composing);
        composing.then(|| TextInputEvent::Compose { text: String::new(), cursor: None })
    }
}

/// Whether the field holds what nobody else is to see.
fn secret(field: &Field) -> bool {
    let purpose = field.state.purpose;
    field.state.hints.is_secret()
        || matches!(purpose, ContentPurpose::Password | ContentPurpose::Pin)
}

fn purpose(field: &Field) -> ImePurpose {
    match field.state.purpose {
        ContentPurpose::Terminal => ImePurpose::Terminal,
        _ => ImePurpose::Normal,
    }
}

/// The text up to where it is too long, with no control characters but the
/// ends of lines and tabs, which a passage has.
fn cut(text: &str) -> String {
    let fits = &text[..text.floor_char_boundary(TYPED_MOST)];
    fits.chars().filter(|letter| !letter.is_control() || "\n\t".contains(*letter)).collect()
}

#[cfg(test)]
mod tests {
    use dukui_platform::{ContentHints, TextInputState};

    use super::*;

    fn field(purpose: ContentPurpose, x: i32) -> Field {
        let state = TextInputState { purpose, ..TextInputState::default() };
        Field { state, caret: Area { x, y: 20, width: 2, height: 32 } }
    }

    fn typing() -> Typing {
        let mut typing = Typing::default();
        typing.field(Some(&field(ContentPurpose::Normal, 10)));
        typing
    }

    fn compose(text: &str, cursor: Option<std::ops::Range<usize>>) -> TextInputEvent {
        TextInputEvent::Compose { text: text.into(), cursor }
    }

    #[test]
    fn the_input_method_is_on_while_a_field_takes_text_and_follows_its_caret() {
        let mut typing = Typing::default();
        let first = field(ContentPurpose::Normal, 10);
        let on = typing.field(Some(&first));
        let purpose = Some(ImePurpose::Normal);
        assert_eq!(on, Wanted { on: Some(true), purpose, caret: Some(first.caret) });
        assert_eq!(typing.field(Some(&first)), Wanted::default(), "nothing is another");
        let moved = field(ContentPurpose::Normal, 18);
        let caret = Some(moved.caret);
        assert_eq!(typing.field(Some(&moved)), Wanted { caret, ..Wanted::default() });
        let purpose = Some(ImePurpose::Terminal);
        let terminal = typing.field(Some(&field(ContentPurpose::Terminal, 18)));
        assert_eq!(terminal, Wanted { purpose, ..Wanted::default() }, "the next field");
        assert_eq!(typing.field(None), Wanted { on: Some(false), ..Wanted::default() });
        assert_eq!(typing.field(Some(&moved)).caret, caret, "a new field is told whole");
    }

    #[test]
    fn a_field_that_holds_a_secret_has_no_input_method() {
        for purpose in [ContentPurpose::Password, ContentPurpose::Pin] {
            let mut typing = typing();
            assert_eq!(typing.field(Some(&field(purpose, 10))).on, Some(false));
        }
        let mut code = field(ContentPurpose::Normal, 10);
        code.state.hints = ContentHints { sensitive_data: true, ..ContentHints::default() };
        let mut typing = typing();
        assert_eq!(typing.field(Some(&code)).on, Some(false));
        assert_eq!(typing.typed(Ime::Commit("か".into())), None);
    }

    #[test]
    fn text_is_composed_and_then_typed() {
        let mut typing = typing();
        assert_eq!(typing.typed(Ime::Enabled), None);
        let composing = typing.typed(Ime::Preedit("かn".into(), Some((4, 4))));
        assert_eq!(composing, Some(compose("かn", Some(4..4))));
        assert_eq!(typing.typed(Ime::Preedit(String::new(), None)), Some(compose("", None)));
        assert_eq!(
            typing.typed(Ime::Commit("缶".into())),
            Some(TextInputEvent::Commit("缶".into()))
        );
        assert_eq!(typing.typed(Ime::Preedit(String::new(), None)), None, "nothing is composed");
        assert_eq!(typing.typed(Ime::Commit(String::new())), None);
    }

    #[test]
    fn a_cursor_inside_a_letter_or_past_the_text_is_brought_to_it() {
        let mut typing = typing();
        let told = typing.typed(Ime::Preedit("か".into(), Some((9, 1))));
        assert_eq!(told, Some(compose("か", Some(0..3))));
    }

    #[test]
    fn what_is_composed_is_given_up_once() {
        let mut typing = typing();
        assert_eq!(typing.interrupted(), None);
        typing.typed(Ime::Preedit("か".into(), None));
        assert_eq!(typing.interrupted(), Some(compose("", None)));
        assert_eq!(typing.interrupted(), None);
        typing.typed(Ime::Preedit("か".into(), None));
        assert_eq!(typing.typed(Ime::Disabled), Some(compose("", None)));
    }

    #[test]
    fn a_passage_too_long_to_type_at_once_is_cut_between_letters() {
        let mut typing = typing();
        let Some(TextInputEvent::Commit(text)) = typing.typed(Ime::Commit("か".repeat(30_000)))
        else {
            panic!("nothing was typed")
        };
        assert_eq!(text.len(), TYPED_MOST / 3 * 3);
    }

    #[test]
    fn what_is_typed_holds_no_control_characters_but_ends_of_lines_and_tabs() {
        let told = typing().typed(Ime::Commit("a\u{1b}[0m\r\nb\tc".into()));
        assert_eq!(told, Some(TextInputEvent::Commit("a[0m\nb\tc".into())));
    }
}
