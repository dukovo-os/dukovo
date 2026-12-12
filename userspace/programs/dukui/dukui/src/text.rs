// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person reads (section 14.2 of the design): a [`Text`] is a
//! translated message with its arguments, words from the person's own
//! data, or words that must not be translated. A message holds its ID and
//! its arguments, never words, and is formatted where it is shown, in the
//! person's language as it is then, so a `Text` kept in state follows a
//! change of language; a client and the log read it in English.
//!
//! A string literal never becomes a `Text` by accident: `Text` converts
//! from `String`, which holds data, but not from `&str`, which a literal
//! is. `t!` makes a message, `Text::data` shows a borrowed slice of data
//! as it is, and `Text::verbatim` marks a literal that is never
//! translated, where a reviewer finds it by searching for the word.
//!
//! [`Reason`] is what every error a person may see implements (section
//! 25.5): one whole sentence that says what went wrong.

use std::borrow::Cow;

/// Something a person reads: a translated message, data, or words that
/// are never translated.
#[derive(Clone, Debug, PartialEq)]
pub struct Text(Words);

/// Where a [`Text`]'s words come from.
#[derive(Clone, Debug, PartialEq)]
enum Words {
    /// A message of the app's or DukUI's translations, by its Fluent ID,
    /// with the arguments its placeables name.
    Message { id: Cow<'static, str>, args: Vec<(Cow<'static, str>, Arg)> },
    /// The person's data, shown as it is.
    Data(String),
    /// Words that are never translated, such as a product's name.
    Verbatim(&'static str),
}

/// One argument of a translated message: text, or a number that the
/// message's plural rules and number formatting read.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// Text, formatted in place: data, or another message, such as an
    /// error's reason.
    Text(Text),
    /// A whole number.
    Integer(i64),
    /// A number with a fraction.
    Number(f64),
}

impl Text {
    /// The person's data borrowed as a `&str`, shown as it is: a slice of
    /// a file's name, a line of a message.
    #[must_use]
    pub fn data(words: &str) -> Text {
        Text(Words::Data(words.to_owned()))
    }

    /// Words that must not be translated, such as a product's name in a
    /// credit. Everything else a person reads is a message (`t!`) or data.
    #[must_use]
    pub fn verbatim(words: &'static str) -> Text {
        Text(Words::Verbatim(words))
    }

    /// The message `id` of the translations, with no arguments yet. `t!`
    /// calls it after checking `id` and its arguments against the English
    /// file; an app writes `t!`.
    #[doc(hidden)]
    #[must_use]
    pub fn message(id: impl Into<Cow<'static, str>>) -> Text {
        Text(Words::Message { id: id.into(), args: Vec::new() })
    }

    /// The message with the argument `name` set to `value`, for `t!`.
    ///
    /// # Panics
    ///
    /// When the text is not a message, which `t!` never gives it.
    #[doc(hidden)]
    #[must_use]
    pub fn arg(mut self, name: impl Into<Cow<'static, str>>, value: impl Into<Arg>) -> Text {
        let Words::Message { args, .. } = &mut self.0 else {
            panic!("only a message takes arguments");
        };
        args.push((name.into(), value.into()));
        self
    }
}

impl From<String> for Text {
    fn from(data: String) -> Text {
        Text(Words::Data(data))
    }
}

impl From<&String> for Text {
    fn from(data: &String) -> Text {
        Text(Words::Data(data.clone()))
    }
}

impl From<Text> for Arg {
    fn from(text: Text) -> Arg {
        Arg::Text(text)
    }
}

impl From<String> for Arg {
    fn from(data: String) -> Arg {
        Arg::Text(Text::from(data))
    }
}

impl From<&String> for Arg {
    fn from(data: &String) -> Arg {
        Arg::Text(Text::from(data))
    }
}

impl From<&str> for Arg {
    /// A borrowed argument is data, as [`Text::data`] is: a message's
    /// words come from the translations, never from a literal here.
    fn from(data: &str) -> Arg {
        Arg::Text(Text::data(data))
    }
}

impl From<f64> for Arg {
    fn from(number: f64) -> Arg {
        Arg::Number(number)
    }
}

impl From<f32> for Arg {
    fn from(number: f32) -> Arg {
        Arg::Number(f64::from(number))
    }
}

/// Whole numbers that fit an `i64` exactly.
macro_rules! integer_args {
    ($($kind:ty),*) => {$(
        impl From<$kind> for Arg {
            fn from(number: $kind) -> Arg {
                Arg::Integer(i64::from(number))
            }
        }
    )*};
}

integer_args!(i8, i16, i32, i64, u8, u16, u32);

impl From<usize> for Arg {
    /// A count: no collection holds more than `i64::MAX` items, and a
    /// larger value is shown as the largest.
    fn from(count: usize) -> Arg {
        Arg::Integer(i64::try_from(count).unwrap_or(i64::MAX))
    }
}

impl From<u64> for Arg {
    /// A size or a count; one past `i64::MAX` is shown as the largest.
    fn from(count: u64) -> Arg {
        Arg::Integer(i64::try_from(count).unwrap_or(i64::MAX))
    }
}

/// The reason a sender's `.then` gets when the command it sent ended
/// without the answer it expects: a bug a debug build panics on.
/// A value `t!` and `#[derive(Reason)]` take as a message's argument: a
/// number, the person's data (`String`, `&str`), a [`Text`], or any
/// [`Reason`] by reference, whose sentence goes in whole (section 25.5).
#[doc(hidden)]
pub trait TextArg {
    /// The argument.
    fn into_arg(self) -> Arg;
}

impl TextArg for Text {
    fn into_arg(self) -> Arg {
        Arg::Text(self)
    }
}

impl TextArg for String {
    fn into_arg(self) -> Arg {
        Arg::from(self)
    }
}

impl TextArg for &String {
    fn into_arg(self) -> Arg {
        Arg::from(self)
    }
}

impl TextArg for &str {
    fn into_arg(self) -> Arg {
        Arg::from(self)
    }
}

impl<R: Reason + ?Sized> TextArg for &R {
    fn into_arg(self) -> Arg {
        Arg::Text(self.reason())
    }
}

macro_rules! number_text_args {
    ($($kind:ty),*) => {$(
        impl TextArg for $kind {
            fn into_arg(self) -> Arg {
                Arg::from(self)
            }
        }

        impl TextArg for &$kind {
            fn into_arg(self) -> Arg {
                Arg::from(*self)
            }
        }
    )*};
}

number_text_args!(i8, i16, i32, i64, u8, u16, u32, u64, usize, f32, f64);

pub(crate) fn no_answer() -> Text {
    Text::message("dukui-no-answer")
}

/// Says what went wrong, in the person's words: a whole sentence, with its
/// capital and its full stop ("The disk is full."), which a view places
/// after a sentence that says what failed. `#[derive(Reason)]` writes it
/// from a Fluent ID on each variant of an error. Its `Display` and `Debug`
/// stay for developers.
pub trait Reason {
    /// The sentence.
    fn reason(&self) -> Text;
}

impl Reason for Text {
    fn reason(&self) -> Text {
        self.clone()
    }
}

impl<R: Reason + ?Sized> Reason for &R {
    fn reason(&self) -> Text {
        (**self).reason()
    }
}

#[cfg(test)]
mod tests {
    use super::{Arg, Reason, Text};

    #[test]
    fn a_message_is_its_id_and_arguments() {
        let reason = Text::message("note-error-disk-full");
        let text =
            Text::message("note-save-error").arg("count", 2usize).arg("reason", reason.clone());
        assert_eq!(text, Text::message("note-save-error").arg("count", 2).arg("reason", reason));
        assert_ne!(text, Text::message("note-save-error").arg("count", 3));
        assert_ne!(Text::message("Plans"), Text::data("Plans"), "an ID is not words");
    }

    #[test]
    fn data_and_verbatim_words_differ_in_kind() {
        let name = String::from("Groceries");
        assert_eq!(Text::from(&name), Text::data("Groceries"));
        assert_eq!(Text::from(name), Text::data("Groceries"));
        assert_ne!(Text::data("Dukovo"), Text::verbatim("Dukovo"));
    }

    #[test]
    fn a_borrowed_argument_is_data() {
        assert_eq!(Arg::from("Plans"), Arg::Text(Text::data("Plans")));
        assert_eq!(Arg::from(u64::MAX), Arg::Integer(i64::MAX));
    }

    #[test]
    #[should_panic(expected = "only a message takes arguments")]
    fn data_takes_no_arguments() {
        let _ = Text::data("Plans").arg("count", 1);
    }

    #[test]
    fn a_text_and_a_borrowed_reason_give_their_sentence() {
        let full = Text::message("note-error-disk-full");
        fn reason_of(reason: impl Reason) -> Text {
            reason.reason()
        }
        assert_eq!(reason_of(full.clone()), full);
        assert_eq!(reason_of(&full), full);
    }
}
