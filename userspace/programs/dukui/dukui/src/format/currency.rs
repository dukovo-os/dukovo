// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An amount of money as text (`format::currency`).
//!
//! ICU4X's currency formatter is still experimental, so where a language
//! puts the sign, and with what between, is here, as CLDR's patterns have
//! it; the digits come from ICU4X's decimal formatter. The message calls the
//! function `CURRENCY`, whose one argument holds the amount in plain digits
//! and the code apart by [`SEPARATOR`], so that no digit of a large amount
//! is lost to a float.

use std::borrow::Cow;

use fixed_decimal::{Decimal as Digits, SignedRoundingMode, UnsignedRoundingMode};
use fluent_bundle::types::FluentType;
use fluent_bundle::{FluentArgs, FluentValue};
use intl_memoizer::{IntlLangMemoizer, Memoizable};
use unic_langid::LanguageIdentifier;

use super::locale::{NoData, writing};
use super::number::Decimals;
use crate::{Currency, Decimal, Text};

/// What stands between the amount and the code in the argument of
/// `CURRENCY`: the ASCII unit separator.
const SEPARATOR: char = '\u{1f}';

/// What keeps a sign and its amount on one line.
const NO_BREAK_SPACE: &str = "\u{a0}";

/// Writes `amount` of `currency` as the person's language does, with as many
/// digits after the point as the currency has: "$1,234.50" in the United
/// States, "1.234,50 €" in Germany, "¥1,235" for an amount of yen. More
/// digits are rounded half away from zero. A currency whose sign several
/// countries share, or that has none, is named by its code: "CAD 12.00".
#[must_use]
pub fn currency(amount: impl Into<Decimal>, currency: Currency) -> Text {
    let amount = format!("{}{SEPARATOR}{currency}", amount.into());
    Text::message("dukui-format-currency").arg("amount", Text::data(&amount))
}

/// An amount in plain digits, to be written in the bundle's language.
#[derive(Clone, Debug, PartialEq)]
struct Money {
    amount: String,
    currency: Currency,
}

/// The `CURRENCY` function: the amount and the code that [`currency`]
/// joined. It gives an argument that holds no such two back.
#[expect(non_snake_case, reason = "Fluent's function name")]
pub(crate) fn CURRENCY<'a>(positional: &[FluentValue<'a>], _named: &FluentArgs) -> FluentValue<'a> {
    let Some(given) = positional.first() else { return FluentValue::Error };
    let FluentValue::String(joined) = given else { return given.clone() };
    let money = joined.split_once(SEPARATOR).and_then(|(amount, code)| {
        Some(Money { amount: amount.to_owned(), currency: Currency::code(code)? })
    });
    money.map_or_else(|| given.clone(), |money| FluentValue::Custom(Box::new(money)))
}

/// Where a language puts the sign of a currency, as CLDR's patterns do.
struct Pattern {
    before: bool,
    /// What separates the sign from the amount.
    gap: &'static str,
    /// The country amounts are written for, whose own dollar is "$" alone.
    region: Option<String>,
    /// Whether "¥" alone is China's yuan there, and not Japan's yen.
    yuan: bool,
}

impl Memoizable for Pattern {
    type Args = ();
    type Error = NoData;

    fn construct(language: LanguageIdentifier, (): ()) -> Result<Pattern, NoData> {
        let locale = writing(language);
        let region = locale.region.map(|region| region.to_string());
        let (before, gap) = match (locale.language.as_str(), region.as_deref()) {
            ("de", Some("AT" | "CH" | "LI")) | ("nl", _) => (true, NO_BREAK_SPACE),
            ("pt", region) => (region != Some("PT"), NO_BREAK_SPACE),
            ("es", Some("MX" | "US" | "PR" | "GT" | "HN" | "NI" | "SV" | "PA" | "DO" | "PE")) => {
                (true, "")
            }
            (
                "de" | "fr" | "es" | "it" | "ru" | "uk" | "be" | "bg" | "cs" | "sk" | "pl" | "hu"
                | "ro" | "el" | "hr" | "sl" | "sr" | "lt" | "lv" | "et" | "fi" | "sv" | "nb" | "nn"
                | "no" | "da" | "is" | "ca" | "vi",
                _,
            ) => (false, NO_BREAK_SPACE),
            _ => (true, ""),
        };
        let elsewhere = matches!(region.as_deref(), Some("TW" | "HK" | "MO"));
        let yuan = locale.language.as_str() == "zh" && !elsewhere;
        Ok(Pattern { before, gap, region, yuan })
    }
}

impl Pattern {
    /// `digits` of `currency` with its sign, and with a minus first of all.
    fn apply(&self, digits: &str, minus: bool, currency: Currency) -> String {
        let code = currency.as_str();
        let home = |country: &str| self.region.as_deref().is_none_or(|region| region == country);
        let sign = match code {
            "USD" if home("US") => "$",
            "USD" => "US$",
            "EUR" => "€",
            "GBP" => "£",
            "JPY" if self.yuan => "JP¥",
            "JPY" => "¥",
            "CNY" if self.yuan => "¥",
            "INR" => "₹",
            "KRW" => "₩",
            "ILS" => "₪",
            "VND" => "₫",
            code => code,
        };
        // Letters would run into the digits.
        let lettered = sign.ends_with(|last: char| last.is_ascii_alphabetic());
        let gap = if lettered { NO_BREAK_SPACE } else { self.gap };
        let minus = if minus { "-" } else { "" };
        if self.before {
            format!("{minus}{sign}{gap}{digits}")
        } else {
            format!("{minus}{digits}{gap}{sign}")
        }
    }
}

impl Money {
    /// The amount in digits with the places of the currency, and whether it
    /// is below zero.
    fn digits(&self) -> Option<(Digits, bool)> {
        let places = self.currency.minor_unit_digits().unwrap_or(2);
        let mut digits: Digits = self.amount.parse().ok()?;
        let half_up = SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand);
        digits.round_with_mode(-i16::from(places), half_up);
        digits.trim_end();
        digits.pad_end(-i16::from(places));
        let minus = digits.sign() == fixed_decimal::Sign::Negative && !digits.absolute.is_zero();
        Some((digits.with_sign(fixed_decimal::Sign::None), minus))
    }
}

impl FluentType for Money {
    fn duplicate(&self) -> Box<dyn FluentType + Send> {
        Box::new(self.clone())
    }

    fn as_string(&self, intls: &IntlLangMemoizer) -> Cow<'static, str> {
        let written = self.digits().and_then(|(digits, minus)| {
            let written = |decimals: &Decimals| decimals.0.format_to_string(&digits);
            let digits = intls.with_try_get::<Decimals, _, _>(true, written).ok()?;
            let applied = |pattern: &Pattern| pattern.apply(&digits, minus, self.currency);
            intls.with_try_get::<Pattern, _, _>((), applied).ok()
        });
        written.unwrap_or_else(|| self.plain()).into()
    }

    fn as_string_threadsafe(
        &self,
        _intls: &intl_memoizer::concurrent::IntlLangMemoizer,
    ) -> Cow<'static, str> {
        self.plain().into()
    }
}

impl Money {
    /// The code and the plain digits, where a language has no data.
    fn plain(&self) -> String {
        format!("{} {}", self.currency, self.amount)
    }
}

#[cfg(test)]
mod tests {
    use super::currency;
    use crate::i18n::{Catalog, Translations};
    use crate::{Currency, Decimal};

    fn written(tag: &str, amount: &str, of: Currency) -> String {
        let translations = Translations::new(&[tag], &Catalog::new());
        let amount: Decimal = amount.parse().expect("a decimal");
        let written = translations.format(&currency(amount, of));
        written.replace(['\u{2068}', '\u{2069}'], "").replace('\u{a0}', " ")
    }

    #[test]
    fn the_sign_stands_where_the_language_has_it() {
        assert_eq!(written("en-US", "1234.5", Currency::USD), "$1,234.50");
        assert_eq!(written("en-US", "1234.5", Currency::EUR), "€1,234.50");
        assert_eq!(written("de-DE", "1234.5", Currency::EUR), "1.234,50 €");
        assert_eq!(written("nl-NL", "1234.5", Currency::EUR), "€ 1.234,50");
        assert_eq!(written("pt-BR", "12", Currency::BRL), "BRL 12,00");
        assert_eq!(written("en-GB", "3", Currency::USD), "US$3.00");
        assert_eq!(written("en-US", "3", Currency::CAD), "CAD 3.00");
    }

    #[test]
    fn one_sign_never_stands_for_two_currencies() {
        assert_eq!(written("ja-JP", "12", Currency::JPY), "¥12");
        assert_eq!(written("ja-JP", "12", Currency::CNY), "CNY 12.00");
        assert_eq!(written("zh-CN", "12", Currency::JPY), "JP¥12");
        assert_eq!(written("zh-CN", "12", Currency::CNY), "¥12.00");
        assert_eq!(written("zh-TW", "12", Currency::JPY), "¥12");
    }

    #[test]
    fn an_amount_has_the_digits_of_its_currency_and_loses_none() {
        assert_eq!(written("en-US", "1234.5", Currency::JPY), "¥1,235");
        assert_eq!(written("en-US", "0.125", Currency::USD), "$0.13", "half goes up");
        assert_eq!(written("en-US", "1.5", Currency::KWD), "KWD 1.500");
        assert_eq!(written("en-US", "-5", Currency::USD), "-$5.00");
        assert_eq!(written("en-US", "-0.001", Currency::USD), "$0.00", "nothing is not owed");
        let large = written("en-US", "9007199254740993.01", Currency::USD);
        assert_eq!(large, "$9,007,199,254,740,993.01", "a float would lose a dollar");
    }
}
