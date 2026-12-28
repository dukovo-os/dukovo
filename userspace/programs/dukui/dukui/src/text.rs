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
//!
//! [`contains`] is how a search box matches: as the person's language
//! folds case and accents.

use crate::Choices;
use std::borrow::Cow;

use crate::collate;
use crate::i18n::Translations;
use crate::recording::kept::{Own, Unkept};

thread_local! {
    /// What the log and an MCP client read.
    static ENGLISH: Translations = Translations::english();
}

/// Holds something a person reads: a translated message, data, or words
/// that are never translated.
#[derive(Clone, Debug, PartialEq)]
pub struct Text(Words);

/// Where a [`Text`]'s words come from.
#[derive(Clone, Debug, PartialEq)]
enum Words {
    /// A message of the app's or DukUI's translations, by its Fluent ID,
    /// with the arguments its placeables name.
    /// `english` is the message's English entry (its value and
    /// attributes, and the entries it refers to) as `t!` embedded it, so
    /// English needs no registry.
    Message { id: Cow<'static, str>, english: English, args: Vec<(Cow<'static, str>, Arg)> },
    /// The person's data, shown as it is.
    Data(String),
    /// Words that are never translated, such as a product's name.
    Verbatim(&'static str),
}

/// A message's English Fluent source. Two messages are equal when their
/// IDs and arguments are, wherever each one's English came from.
#[derive(Clone, Copy, Debug)]
struct English(Option<&'static str>);

impl PartialEq for English {
    fn eq(&self, _: &English) -> bool {
        true
    }
}

/// What a [`Text`] holds, for the translations that format it.
pub(crate) enum Parts<'a> {
    /// A message: its ID, its English entry if the macro embedded one,
    /// and its arguments.
    Message { id: &'a str, english: Option<&'static str>, args: &'a [(Cow<'static, str>, Arg)] },
    /// Words that are shown as they are.
    Words(&'a str),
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
        Text(Words::Message { id: id.into(), english: English(None), args: Vec::new() })
    }

    /// The message `id` with its English entry `source`, which `t!` and
    /// the derives embed next to the ID: `id = value` and its `.attribute
    /// = value` lines, as the English file has them, then the terms and
    /// messages it refers to.
    #[doc(hidden)]
    #[must_use]
    pub fn message_in(id: impl Into<Cow<'static, str>>, source: &'static str) -> Text {
        Text(Words::Message { id: id.into(), english: English(Some(source)), args: Vec::new() })
    }

    /// What the text holds.
    pub(crate) fn parts(&self) -> Parts<'_> {
        match &self.0 {
            Words::Message { id, english, args } => Parts::Message { id, english: english.0, args },
            Words::Data(words) => Parts::Words(words),
            Words::Verbatim(words) => Parts::Words(words),
        }
    }

    /// The person's data itself, which nothing then copies, or else the text.
    pub(crate) fn into_data(self) -> Result<String, Text> {
        match self.0 {
            Words::Data(words) => Ok(words),
            words => Err(Text(words)),
        }
    }

    /// Whether the text is the person's data.
    pub(crate) fn is_data(&self) -> bool {
        matches!(self.0, Words::Data(_))
    }

    /// The text in English, as the log and an MCP client read it
    /// (section 14.2 of the design).
    #[must_use]
    pub fn in_english(&self) -> String {
        ENGLISH.with(|english| english.format(self))
    }

    /// The attribute `name` of the message the text is, in English.
    pub(crate) fn english_attribute(&self, name: &str) -> Option<String> {
        ENGLISH.with(|english| english.attribute(self, name))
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

impl Text {
    /// The words as they read before translations are applied: the data
    /// or the literal as it is, and for a message its ID, which is what a
    /// log and the tests of a layout read.
    pub(crate) fn untranslated(&self) -> Cow<'_, str> {
        match &self.0 {
            Words::Message { id, .. } => Cow::Borrowed(id),
            Words::Data(words) => Cow::Borrowed(words),
            Words::Verbatim(words) => Cow::Borrowed(words),
        }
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

/// A command field as a message argument, when its type reads as text.
/// The derive writes `(&Probe(field)).probe()` for each field with both
/// traits in scope: the method on `Probe` itself wins over the one on a
/// reference to it, so a field of a [`TextArg`] type gives its argument
/// and any other type gives none, with no bound the derive would have to
/// know. The message then lacks that argument, and a translation that
/// uses it falls back to English.
#[doc(hidden)]
pub struct Probe<'a, T>(pub &'a T);

/// The probe of a type that is a [`TextArg`].
#[doc(hidden)]
pub trait Readable {
    /// The argument.
    fn probe(&self) -> Option<Arg>;
}

impl<T: TextArg + Clone> Readable for Probe<'_, T> {
    fn probe(&self) -> Option<Arg> {
        Some(self.0.clone().into_arg())
    }
}

/// The probe of any other type.
#[doc(hidden)]
pub trait Unreadable {
    /// None.
    fn probe(&self) -> Option<Arg>;
}

impl<T> Unreadable for &Probe<'_, T> {
    fn probe(&self) -> Option<Arg> {
        None
    }
}

/// The probe of a command's value that is one of [`Choices`]: the derive
/// writes `(&Probe(value)).choice()`, resolved as `probe` is.
#[doc(hidden)]
pub trait Chosen {
    /// What the value reads as.
    fn choice(&self) -> Option<Text>;
}

impl<T: Choices> Chosen for Probe<'_, T> {
    fn choice(&self) -> Option<Text> {
        Some(self.0.label())
    }
}

/// The probe of a value of any other type.
#[doc(hidden)]
pub trait Unchosen {
    /// None.
    fn choice(&self) -> Option<Text>;
}

impl<T> Unchosen for &Probe<'_, T> {
    fn choice(&self) -> Option<Text> {
        None
    }
}

pub(crate) fn no_answer() -> Text {
    Text::message("dukui-no-answer")
}

/// Why Undo, or Redo when `redo`, cannot run: there is nothing to undo.
pub(crate) fn nothing_to_undo(redo: bool) -> Text {
    Text::message(if redo { "dukui-undo-nothing-to-redo" } else { "dukui-undo-nothing-to-undo" })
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

/// Whether `haystack` holds `needle`, as a search box matches: without
/// regard to case or accents, as the person's language folds them, so
/// "cafe" finds "Café", and in Swedish "o" does not find "ö", which is a
/// letter of its own. An empty needle is in every text, so an empty search
/// box lists everything.
#[must_use]
pub fn contains(haystack: &str, needle: &str) -> bool {
    let language = crate::i18n::locale();
    collate::fold(haystack, &language).contains(&collate::fold(needle, &language))
}

impl Own for Text {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        match &self.0 {
            Words::Message { id, args, .. } => {
                let args = args.iter().map(|(name, value)| (name.clone().into_owned(), value));
                let args = args.map(|(name, value)| Ok(serde_json::json!([name, value.keep()?])));
                let args = args.collect::<Result<Vec<_>, Unkept>>()?;
                Ok(serde_json::json!({ "message": id, "args": args }))
            }
            Words::Data(words) => Ok(words.clone().into()),
            Words::Verbatim(words) => Ok((*words).into()),
        }
    }

    fn back(from: &serde_json::Value) -> Option<Text> {
        if let Some(words) = from.as_str() {
            return Some(Text::data(words));
        }
        let mut text = Text::message(from.get("message")?.as_str()?.to_owned());
        for arg in from.get("args")?.as_array()? {
            text = text.arg(arg.get(0)?.as_str()?.to_owned(), Arg::back(arg.get(1)?)?);
        }
        Some(text)
    }
}

impl Own for Arg {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        Ok(match self {
            Arg::Text(text) => serde_json::json!({ "text": text.keep()? }),
            Arg::Integer(number) => (*number).into(),
            Arg::Number(number) => serde_json::json!({ "number": number }),
        })
    }

    fn back(from: &serde_json::Value) -> Option<Arg> {
        if let Some(text) = from.get("text") {
            return Text::back(text).map(Arg::Text);
        }
        if let Some(number) = from.get("number") {
            return number.as_f64().map(Arg::Number);
        }
        from.as_i64().map(Arg::Integer)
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
    fn untranslated_words_are_the_id_or_the_literal() {
        assert_eq!(Text::message("note-save").untranslated(), "note-save");
        assert_eq!(Text::data("Plans").untranslated(), "Plans");
        assert_eq!(Text::verbatim("10:42").untranslated(), "10:42");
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
    fn the_english_a_message_carries_is_not_part_of_its_identity() {
        let embedded = Text::message_in("note-gone", "note-gone = The note is gone.\n");
        assert_eq!(embedded, Text::message("note-gone"));
        assert_eq!(embedded.in_english(), "The note is gone.");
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

    #[test]
    fn a_search_finds_text_whatever_its_case_or_accents() {
        crate::i18n::set_person(&["en-US".parse().expect("a language tag")]);
        assert!(super::contains("Café Crème", "cafe"));
        assert!(super::contains("Café Crème", "CRÈME"));
        assert!(super::contains("cafe", "Café"));
        assert!(super::contains("Straße", "strasse"));
        assert!(!super::contains("Café", "tea"));
        assert!(!super::contains("", "a"));
    }

    #[test]
    fn an_empty_search_finds_everything() {
        assert!(super::contains("anything", ""));
        assert!(super::contains("", ""));
    }

    #[test]
    fn a_search_keeps_the_letters_the_language_counts_as_its_own() {
        crate::i18n::set_person(&["sv-SE".parse().expect("a language tag")]);
        assert!(!super::contains("Östersund", "ostersund"));
        assert!(super::contains("Östersund", "öster"));
        crate::i18n::set_person(&["de-DE".parse().expect("a language tag")]);
        assert!(super::contains("Östersund", "ostersund"));
    }

    #[test]
    fn a_turkish_search_tells_the_dotted_and_dotless_i_apart() {
        crate::i18n::set_person(&["tr-TR".parse().expect("a language tag")]);
        assert!(super::contains("Işık", "ışık"));
        assert!(!super::contains("Işık", "isik"));
        assert!(super::contains("İstanbul", "istanbul"));
    }
}
