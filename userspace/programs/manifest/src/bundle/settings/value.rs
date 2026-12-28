// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The values of an app's settings, held to the facts of its manifest, and
//! its pages in a person's language.
//!
//! A value crosses two borders on its way: Settings asks bundled(8) to write
//! it, and bundled writes it into the app's stored file. Both hold it to the
//! same row, here, so that neither takes the other's word for it.

use serde_json::Value as Json;

use super::*;

/// What a setting is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValue {
    /// A switch is on, or off.
    Switch(bool),
    /// A number, counted in its last place: 25 of a row with one decimal is
    /// 2.5.
    Number(i64),
    /// The ID of a choice.
    Choice(String),
    /// A line of text.
    Text(String),
}

impl SettingsRow {
    /// What the setting is until somebody changes it; none for a row that
    /// keeps nothing.
    #[must_use]
    pub fn default_value(&self) -> Option<SettingValue> {
        Some(match self {
            Self::Switch { default, .. } => SettingValue::Switch(*default),
            Self::Number { default, .. } => SettingValue::Number(*default),
            Self::Choice { default, .. } => SettingValue::Choice(default.0.clone()),
            Self::Text { default, .. } => SettingValue::Text(default.clone()),
            Self::Heading { .. } | Self::Button { .. } => return None,
        })
    }

    /// Whether the setting can be `value`.
    ///
    /// # Errors
    ///
    /// What the row says against it. A number need not be on a step: a step
    /// is what one press changes, and the app may have chosen another.
    pub fn takes(&self, value: &SettingValue) -> Result<(), String> {
        let id = self.id();
        match (self, value) {
            (Self::Switch { .. }, SettingValue::Switch(_)) => Ok(()),
            (Self::Number { min, max, .. }, SettingValue::Number(number)) => {
                if (min..=max).contains(&number) {
                    Ok(())
                } else {
                    Err(format!("{id} is {min} to {max}, and not {number}"))
                }
            }
            (Self::Choice { choices, .. }, SettingValue::Choice(chosen)) => {
                if choices.iter().any(|choice| choice.id == *chosen) {
                    Ok(())
                } else {
                    Err(format!("`{}` is not one of {id}'s choices", chosen.escape_debug()))
                }
            }
            (Self::Text { max, .. }, SettingValue::Text(text)) => {
                if text.chars().count() > *max as usize {
                    Err(format!("{id} has at most {max} characters"))
                } else if text.chars().any(char::is_control) || hides_characters(text) {
                    Err(format!("{id} is one line, with no character that does not show"))
                } else {
                    Ok(())
                }
            }
            _ => Err(format!("{id} is another kind of setting")),
        }
    }

    /// The value that `text`, as [`SettingValue::to_line`] writes it, says of
    /// this row, held to what the row takes.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn value_of_line(&self, text: &str) -> Result<SettingValue, String> {
        let json: Json =
            serde_json::from_str(text).map_err(|_| format!("{} got no value", self.id()))?;
        let value = match (self, json) {
            (Self::Switch { .. }, Json::Bool(on)) => Some(SettingValue::Switch(on)),
            (Self::Number { .. }, Json::Number(number)) => {
                number.as_i64().map(SettingValue::Number)
            }
            (Self::Choice { .. }, Json::String(id)) => Some(SettingValue::Choice(id)),
            (Self::Text { .. }, Json::String(text)) => Some(SettingValue::Text(text)),
            _ => None,
        };
        let value = value.ok_or_else(|| format!("{} is another kind of setting", self.id()))?;
        self.takes(&value)?;
        Ok(value)
    }

    /// The value that the app's stored file says with `stored`, held to what
    /// the row takes.
    ///
    /// # Errors
    ///
    /// Why it cannot be used, such as one that an older version stored and
    /// this one takes no more.
    pub fn value_of_stored(&self, stored: &toml::Value) -> Result<SettingValue, String> {
        let value = match (self, stored) {
            (Self::Switch { .. }, toml::Value::Boolean(on)) => SettingValue::Switch(*on),
            (Self::Number { decimals, .. }, stored) => {
                let scale = 10_i64.pow(u32::from((*decimals).min(DECIMALS_MAX)));
                let number = match stored {
                    toml::Value::Integer(number) => number.checked_mul(scale),
                    toml::Value::Float(number) => counted(*number, usize::from(*decimals)),
                    _ => return Err(format!("{} is no number in the file", self.id())),
                };
                let number = number.ok_or_else(|| {
                    format!("{} is further from 0 than any row counts", self.id())
                })?;
                SettingValue::Number(number)
            }
            (Self::Choice { .. }, toml::Value::String(id)) => SettingValue::Choice(id.clone()),
            (Self::Text { .. }, toml::Value::String(text)) => SettingValue::Text(text.clone()),
            _ => return Err(format!("{} is another kind of value in the file", self.id())),
        };
        self.takes(&value)?;
        Ok(value)
    }

    /// `value` as the app's stored file has it.
    #[must_use]
    pub fn stored_value(&self, value: &SettingValue) -> toml::Value {
        match value {
            SettingValue::Switch(on) => toml::Value::Boolean(*on),
            SettingValue::Choice(text) | SettingValue::Text(text) => {
                toml::Value::String(text.clone())
            }
            SettingValue::Number(number) => match self {
                Self::Number { decimals, .. } if *decimals > 0 => {
                    let text = shown(*number, usize::from(*decimals));
                    text.parse().map_or(toml::Value::Integer(*number), toml::Value::Float)
                }
                _ => toml::Value::Integer(*number),
            },
        }
    }
}

impl SettingValue {
    /// The value as the one line in which it is asked for.
    #[must_use]
    pub fn to_line(&self) -> String {
        match self {
            Self::Switch(on) => Json::Bool(*on),
            Self::Number(number) => Json::from(*number),
            Self::Choice(text) | Self::Text(text) => Json::String(text.clone()),
        }
        .to_string()
    }
}

/// `number` as `decimals` places count it; none when it has no such count.
fn counted(number: f64, decimals: usize) -> Option<i64> {
    // The digits are moved and not multiplied, so that none is rounded twice.
    let digits: String = format!("{number:.decimals$}").chars().filter(|c| *c != '.').collect();
    digits.parse().ok().filter(|n| (-NUMBER_MAX..=NUMBER_MAX).contains(n))
}

/// `number`, counted in the last of `decimals` places, with its point.
#[must_use]
pub fn shown(number: i64, decimals: usize) -> String {
    let sign = if number < 0 { "-" } else { "" };
    let digits = format!("{:0width$}", number.unsigned_abs(), width = decimals + 1);
    let (whole, places) = digits.split_at(digits.len() - decimals);
    if places.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{places}") }
}

/// The translations of `all` for a person who reads `languages`, the one they
/// like best first: for each language its own, and then that of the language
/// without its country. English is what the manifest itself is in, so nothing
/// comes after it.
#[must_use]
pub fn translations_for<'a>(
    all: &'a Map<Language, Translation>,
    languages: &[&str],
) -> Vec<&'a Translation> {
    let mut found: Vec<&Translation> = Vec::new();
    for language in languages {
        let main = language.split('-').next().unwrap_or_default();
        for tag in [*language, main] {
            let its = all.iter().find(|(known, _)| known.0.eq_ignore_ascii_case(tag));
            if let Some((_, its)) = its
                && found.iter().all(|other| !core::ptr::eq(*other, its))
            {
                found.push(its);
            }
        }
        if main.eq_ignore_ascii_case("en") {
            break;
        }
    }
    found
}

impl SettingsPage {
    /// The page with its words in the first of `translations` that has each.
    #[must_use]
    pub fn said_in(&self, translations: &[&Translation]) -> SettingsPage {
        let said = |name: &str| {
            translations.iter().find_map(|its| its.settings.get(name)).map(|line| line.0.clone())
        };
        let mut page = self.clone();
        let id = self.id.0.clone();
        if let Some(title) = said(&id) {
            page.title = LauncherName(title);
        }
        if let Some(words) = said(&format!("{id}:search")) {
            // The English words find it still: a person may know the app by them.
            let words = search_words(&words).map(|word| Label(word.into()));
            page.search.extend(words.take(SEARCH_MAX));
        }
        for row in &mut page.rows {
            let name = format!("{id}.{}", row.id());
            let (label, detail) = match row {
                SettingsRow::Heading { title, .. } => (title, None),
                SettingsRow::Switch { label, detail, .. }
                | SettingsRow::Number { label, detail, .. }
                | SettingsRow::Text { label, detail, .. }
                | SettingsRow::Button { label, detail, .. }
                | SettingsRow::Choice { label, detail, .. } => (label, detail.as_mut()),
            };
            if let Some(text) = said(&name) {
                *label = Label(text);
            }
            if let Some(detail) = detail
                && let Some(text) = said(&format!("{name}:detail"))
            {
                *detail = Detail(text);
            }
            if let SettingsRow::Choice { choices, .. } = row {
                for choice in choices {
                    if let Some(text) = said(&format!("{name}.{}", choice.id)) {
                        choice.label = Label(text);
                    }
                }
            }
        }
        page
    }
}

#[cfg(test)]
mod tests;
