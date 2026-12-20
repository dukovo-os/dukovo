// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lists in prose (`format::list`), through ICU4X's list formatter.
//!
//! The list is a message that calls the function `LIST`, which Fluent
//! cannot give a variable number of values: the items travel in one
//! argument, apart by [`SEPARATOR`], a control character no text shows.

use std::borrow::Cow;

use fluent_bundle::types::FluentType;
use fluent_bundle::{FluentArgs, FluentValue};
use icu_list::ListFormatter;
use icu_list::options::ListFormatterOptions;
use intl_memoizer::{IntlLangMemoizer, Memoizable};
use unic_langid::LanguageIdentifier;

use super::locale::{NoData, locale_of, writing};
use crate::Text;

/// What stands between the items in the argument of `LIST`: the ASCII unit
/// separator.
const SEPARATOR: char = '\u{1f}';

/// `items` as a list in the person's language: `A, B and C` in English,
/// `A, B und C` in German. The items are shown as they are, so they are the
/// person's data (names, tags, files) and not messages; an item that
/// holds the unit separator control character loses it.
#[must_use]
pub fn list<I>(items: I) -> Text
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut joined = String::new();
    for (position, item) in items.into_iter().enumerate() {
        if position > 0 {
            joined.push(SEPARATOR);
        }
        joined.extend(item.as_ref().chars().filter(|&letter| letter != SEPARATOR));
    }
    Text::message("dukui-format-list").arg("items", Text::data(&joined))
}

/// The items of a list, to be written in the bundle's language.
#[derive(Clone, Debug, PartialEq)]
struct Items(Vec<String>);

/// The `LIST` function: the items [`list`] joined, to be written as a
/// list in the bundle's language. It gives its argument back when that is
/// no text.
#[expect(non_snake_case, reason = "Fluent's function name")]
pub(crate) fn LIST<'a>(positional: &[FluentValue<'a>], _named: &FluentArgs) -> FluentValue<'a> {
    match positional.first() {
        Some(FluentValue::String(joined)) => {
            let items = if joined.is_empty() {
                Vec::new()
            } else {
                joined.split(SEPARATOR).map(str::to_owned).collect()
            };
            FluentValue::Custom(Box::new(Items(items)))
        }
        Some(other) => other.clone(),
        None => FluentValue::Error,
    }
}

/// The list formatter of a language.
struct Formatter(ListFormatter);

impl Memoizable for Formatter {
    type Args = ();
    type Error = NoData;

    fn construct(language: LanguageIdentifier, (): ()) -> Result<Formatter, NoData> {
        ListFormatter::try_new_and(
            (&locale_of(&writing(language))).into(),
            ListFormatterOptions::default(),
        )
        .map(Formatter)
        .map_err(|_| NoData)
    }
}

impl FluentType for Items {
    fn duplicate(&self) -> Box<dyn FluentType + Send> {
        Box::new(self.clone())
    }

    fn as_string(&self, intls: &IntlLangMemoizer) -> Cow<'static, str> {
        let written = intls
            .with_try_get::<Formatter, _, _>((), |formatter| {
                formatter.0.format_to_string(self.0.iter().map(String::as_str))
            })
            .ok();
        // A language ICU4X has no list data for reads the items one after
        // the other, as a language with no conjunction does.
        written.unwrap_or_else(|| self.0.join(", ")).into()
    }

    fn as_string_threadsafe(
        &self,
        _intls: &intl_memoizer::concurrent::IntlLangMemoizer,
    ) -> Cow<'static, str> {
        self.0.join(", ").into()
    }
}
