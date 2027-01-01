// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Numbers, percentages and sizes of data (`format::number`, `percent` and
//! `bytes`), through ICU4X's decimal formatter.
//!
//! The formatters are messages that call Fluent's `NUMBER`, so the digits,
//! the separators and the grouping are the language's of the window that
//! shows them, and a translation can restate a message to change the words
//! around a number. [`render`] is the bundle's number formatter: it is what
//! `{ $count }` and `{ NUMBER($count) }` print in every message.

use fixed_decimal::{Decimal, FloatPrecision};
use fluent_bundle::types::{FluentNumber, FluentNumberStyle};
use icu_decimal::DecimalFormatter;
use icu_decimal::options::{DecimalFormatterOptions, GroupingStrategy};
use intl_memoizer::{IntlLangMemoizer, Memoizable};
use unic_langid::LanguageIdentifier;

use super::locale::{NoData, locale_of, writing};
use crate::Text;
use crate::text::Arg;
use crate::time::settings::time_settings;

/// The decimal formatter of a language, with or without grouping.
pub(super) struct Decimals(pub(super) DecimalFormatter);

impl Memoizable for Decimals {
    type Args = bool;
    type Error = NoData;

    fn construct(language: LanguageIdentifier, grouping: bool) -> Result<Decimals, NoData> {
        let mut options = DecimalFormatterOptions::default();
        options.grouping_strategy =
            Some(if grouping { GroupingStrategy::Auto } else { GroupingStrategy::Never });
        DecimalFormatter::try_new((&locale_of(&writing(language))).into(), options)
            .map(Decimals)
            .map_err(|_| NoData)
    }
}

/// Where a language puts the percent sign, as CLDR's percent patterns do.
struct Percent {
    /// The sign comes before the number (`%50` in Turkish).
    before: bool,
    /// What separates the sign from the number, if anything.
    gap: Option<char>,
}

impl Percent {
    /// A no-break space, as German writes `50 %`.
    const NO_BREAK_SPACE: char = '\u{a0}';
    /// A narrow no-break space, as French writes `50 %`.
    const NARROW_NO_BREAK_SPACE: char = '\u{202f}';

    /// The pattern of `language`'s CLDR percent format.
    fn of(language: &LanguageIdentifier) -> Percent {
        let region = language.region.map(|region| region.to_string());
        let in_switzerland = region.as_deref() == Some("CH");
        let (before, gap) = match language.language.as_str() {
            "tr" => (true, None),
            "fr" if !in_switzerland => (false, Some(Self::NARROW_NO_BREAK_SPACE)),
            "de" if !in_switzerland => (false, Some(Self::NO_BREAK_SPACE)),
            "es" | "ru" | "uk" | "cs" | "sk" | "sv" | "nb" | "da" | "fi" => {
                (false, Some(Self::NO_BREAK_SPACE))
            }
            _ => (false, None),
        };
        Percent { before, gap }
    }

    /// `digits` with the sign set where this language puts it. The sign is
    /// the one of the digits' own script: Arabic digits take the Arabic
    /// percent sign followed by the Arabic letter mark that keeps it from
    /// joining the text after it, and Persian digits their own.
    fn apply(&self, digits: &str) -> String {
        let sign = if digits.chars().any(|digit| ('\u{660}'..='\u{669}').contains(&digit)) {
            "\u{66a}\u{61c}"
        } else if digits.chars().any(|digit| ('\u{6f0}'..='\u{6f9}').contains(&digit)) {
            "\u{66a}"
        } else {
            "%"
        };
        let gap = self.gap.map_or_default(String::from);
        if self.before { format!("{sign}{gap}{digits}") } else { format!("{digits}{gap}{sign}") }
    }
}

impl Memoizable for Percent {
    type Args = ();
    type Error = NoData;

    fn construct(language: LanguageIdentifier, (): ()) -> Result<Percent, NoData> {
        Ok(Percent::of(&writing(language)))
    }
}

/// The most digits after the separator that a translation can ask for, as in
/// ECMA-402. It can write any number there, and each digit takes a byte.
const FRACTION_DIGITS_MOST: i16 = 100;

/// The most digits before the separator that it can ask for, as in ECMA-402.
const INTEGER_DIGITS_MOST: i16 = 21;

/// `asked` digits, or `most` where it is more.
fn digits_of(asked: usize, most: i16) -> i16 {
    i16::try_from(asked).map_or(most, |asked| asked.min(most))
}

/// `number` rounded and padded as its options ask, as ECMA-402 does by
/// default: up to three fraction digits, and none for a percentage.
/// Options that name significant digits give none.
fn rounded(number: &FluentNumber) -> Option<Decimal> {
    let options = &number.options;
    if options.minimum_significant_digits.is_some() || options.maximum_significant_digits.is_some()
    {
        return None;
    }
    let percent = options.style == FluentNumberStyle::Percent;
    let mut digits = Decimal::try_from_f64(number.value, FloatPrecision::RoundTrip).ok()?;
    if percent {
        digits.multiply_pow10(2);
    }
    let fraction = |asked| digits_of(asked, FRACTION_DIGITS_MOST);
    let least_fraction = options.minimum_fraction_digits.map_or(0, fraction);
    let most_fraction = options
        .maximum_fraction_digits
        .map_or(if percent { 0 } else { 3 }, fraction)
        .max(least_fraction);
    digits.round(-most_fraction);
    digits.trim_end();
    digits.pad_end(-least_fraction);
    digits
        .pad_start(options.minimum_integer_digits.map_or(1, |n| digits_of(n, INTEGER_DIGITS_MOST)));
    Some(digits)
}

/// The text of `number` in the language `intls` belongs to.
pub(crate) fn render(number: &FluentNumber, intls: &IntlLangMemoizer) -> String {
    in_language(number, intls).unwrap_or_else(|| plain(number))
}

/// The text of `number` through ICU4X, or `None` for a kind of number it
/// does not format here: a currency, one with significant digits, and one
/// that is not finite.
fn in_language(number: &FluentNumber, intls: &IntlLangMemoizer) -> Option<String> {
    if number.options.style == FluentNumberStyle::Currency {
        return None;
    }
    let digits = rounded(number)?;
    let text = intls
        .with_try_get::<Decimals, _, _>(number.options.use_grouping, |decimals| {
            decimals.0.format_to_string(&digits)
        })
        .ok()?;
    if number.options.style == FluentNumberStyle::Percent {
        return intls.with_try_get::<Percent, _, _>((), |percent| percent.apply(&text)).ok();
    }
    Some(text)
}

/// The text of `number` as Fluent writes one by itself, in no language.
/// Fluent writes as many zeros as it is asked for, whatever their count, and
/// also behind `NaN`.
fn plain(number: &FluentNumber) -> String {
    let mut number = number.clone();
    let asked = number.options.minimum_fraction_digits.filter(|_| number.value.is_finite());
    number.options.minimum_fraction_digits =
        asked.map(|asked| digits_of(asked, FRACTION_DIGITS_MOST).unsigned_abs().into());
    number.as_string().into_owned()
}

/// Writes a number in the person's language: `1,234.5` in English, `1.234,5` in
/// German, `١٬٢٣٤٫٥` in Egyptian Arabic and `12,34,567` in Indian grouping,
/// to three fraction digits.
#[must_use]
pub fn number(value: impl Into<Arg>) -> Text {
    Text::message("dukui-format-number").arg("value", value)
}

/// Gives what stands between the whole and the parts of a number as the
/// person writes numbers: a point in English, a comma in German. It is for reading
/// a number out of a text that the person types, which no number field
/// holds.
#[must_use]
pub fn decimal_point() -> char {
    // Read off a number as `number` writes it, so that the formats the
    // person chose are held to here too.
    let (translations, _) = crate::i18n::pieces::current();
    let written = translations.format(&number(0.5));
    let mut after = written.chars().skip_while(|sign| !sign.is_numeric());
    after.find(|sign| !sign.is_numeric()).unwrap_or('.')
}

/// Writes `text` in the person's language, for what takes words and no [`Text`]: a
/// copy of a time for the clipboard, or a part of one that shows on a line
/// of its own. Words on a window are its [`Text`], which follows the
/// language when that changes.
#[must_use]
pub fn in_words(text: &Text) -> String {
    use crate::i18n::pieces;

    let (translations, _) = pieces::current();
    pieces::without_isolates(&translations.format(text))
}

/// Writes `fraction` as a whole percentage: `0.256` reads `26%`, with the
/// sign where the person's language puts it.
#[must_use]
pub fn percent(fraction: f64) -> Text {
    Text::message("dukui-format-percent").arg("value", fraction)
}

/// The units a size is shown in, a thousand to the next.
const SIZE_UNITS: [&str; 6] = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte", "petabyte"];

/// The units a size is shown in, 1,024 to the next.
const BINARY_UNITS: [&str; 6] =
    ["byte", "kibibyte", "mebibyte", "gibibyte", "tebibyte", "pebibyte"];

/// Writes a size of data in the largest unit that keeps it above one:
/// `999 bytes`, `1.5 MB`, `12.3 GB`, with the unit's name from the
/// language's messages. A person who counts in 1,024s reads `1.4 MiB`. The
/// size of a file in a row is [`file_size`](super::file_size).
#[must_use]
pub fn bytes(count: u64) -> Text {
    // The conversion to a float keeps the 15 digits a size is shown with.
    let step = time_settings().size_step();
    let (scaled, unit) = scaled(count as f64, step, SIZE_UNITS.len());
    size_of(scaled, unit)
}

/// `value` in the `unit`th of the units that the person counts sizes in.
pub(super) fn size_of(value: f64, unit: usize) -> Text {
    let binary = time_settings().binary_sizes();
    let units = if binary { BINARY_UNITS } else { SIZE_UNITS };
    Text::message(format!("dukui-format-size-{}", units[unit])).arg("value", value)
}

/// `count` of a unit of data as the unit that keeps it above one: the number
/// of that unit, and how many times `step` up it is, of the `units` there
/// are.
pub(super) fn scaled(count: f64, step: f64, units: usize) -> (f64, usize) {
    // A size has at most 20 digits, so six units hold any of them.
    let mut scaled = count;
    let mut unit = 0;
    while scaled.abs() >= step && unit + 1 < units {
        scaled /= step;
        unit += 1;
    }
    // A size shown as 1.0 after rounding up from 999.95 reads as the next unit.
    if unit + 1 < units && (scaled.abs() * 10.0).round() >= step * 10.0 {
        scaled /= step;
        unit += 1;
    }
    (scaled, unit)
}
