// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's apps add to the system, as Settings asks bundled(8) for
//! it (ADRs 1273 and 1291): the pages of settings and the entries of each
//! app's signed manifest, what an app's settings are now, and the change of
//! one.
//!
//! `settings` asks for every app that adds something, and `settings ID` for
//! one, with the values it stores. bundled answers with a `document` for each
//! and `ok` at the end, or `error`. With `follow` behind the ID the connection
//! stays open, and the document comes again each time it changes ([`next`]).
//! `set-setting ID MODEL KEY VALUE` has one
//! value written, and `press-button ID PAGE ROW COMMAND SERIAL` has the app run
//! the command of a button that the person pressed. The words are bundled's
//! protocol, whose other end is here, because Settings asks and bundled answers
//! with the same types.

use std::collections::BTreeMap;
use std::io::{self, BufRead};

use manifest::bundle::launchers::Entries;
use manifest::bundle::settings::value::{SettingValue, translations_for};
use manifest::bundle::settings::{ActionName, SettingId, SettingsPage};
use manifest::bundle::{Language, Line, Map, Translation, check_full_id, said_of};
use serde_json::{Value, json};

use super::{LINE_MAX, bad, line};

/// The first word of a [`request`].
pub const ASK: &str = "settings";
/// The first word of a [`set_request`].
pub const SET: &str = "set-setting";
/// The first word of a [`press_request`].
pub const PRESS: &str = "press-button";

/// The most apps that a list has, and that Settings takes.
pub const APPS_MAX: usize = 512;

/// The longest document of one app: what a manifest holds at the most, and
/// the values of its rows.
pub const DOCUMENT_MAX: usize = 1 << 20;

/// The most that all documents of a list have together. An app whose
/// document would go beyond it is left out, which bundled logs.
pub const LIST_BYTES_MAX: usize = 16 << 20;

const TOO_LONG: &str = "what bundled says of the apps is too long";

/// The most characters of why an app's settings cannot be changed.
const WHY_MAX: usize = 200;

/// An app and what it adds to the system.
#[derive(Clone, Debug, PartialEq)]
pub struct Adds {
    /// Its ID, which a change of a setting names it by.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// The number of its maker among those that its ID had on this computer,
    /// from 0 ([`Adds::said_id`]).
    pub maker: u32,
    /// The version that is installed.
    pub version: String,
    /// What its manifest says that it adds.
    pub entries: Entries,
    /// The words of that in other languages.
    pub translations: Map<Language, Translation>,
    /// What its settings are, by the name of their model and their key: those
    /// that its stored file says and its rows take. Empty in a list.
    pub values: Values,
    /// Why its settings cannot be changed now, if they cannot.
    pub fixed: Option<String>,
}

/// The values of an app's settings, by model and key.
pub type Values = BTreeMap<String, BTreeMap<String, SettingValue>>;

/// The request for every app that adds something, with its newline, or for
/// the app `id` with its values.
#[must_use]
pub fn request(id: Option<&str>) -> String {
    id.map_or_else(|| format!("{ASK}\n"), |id| format!("{ASK}\t{id}\n"))
}

/// The request for the app `id` with its values, and again each time that they
/// or what it adds change, with its newline.
#[must_use]
pub fn follow_request(id: &str) -> String {
    format!("{ASK}\t{id}\tfollow\n")
}

/// The request that the setting `key` of `model`, of the app `id`, be
/// `value`, with its newline.
#[must_use]
pub fn set_request(id: &str, model: &str, key: &str, value: &SettingValue) -> String {
    format!("{SET}\t{id}\t{model}\t{key}\t{}\n", value.to_line())
}

/// A button on a page of an app's settings that the person pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pressed {
    /// The app's ID.
    pub id: String,
    /// The page's ID.
    pub page: String,
    /// The button's ID.
    pub row: String,
    /// The command that the button had as it showed. The app may have been
    /// updated since, and a press is for what the person saw.
    pub command: String,
    /// The serial of the event that Settings was told of the press by, 0 for
    /// an act that reaches a program as no event.
    pub serial: u32,
}

/// The request that the app of `pressed` run the command of its button, with
/// its newline.
#[must_use]
pub fn press_request(pressed: &Pressed) -> String {
    let Pressed { id, page, row, command, serial } = pressed;
    format!("{PRESS}\t{id}\t{page}\t{row}\t{command}\t{serial}\n")
}

/// The document of the app `id`, whose maker has the number `maker`. `manifest`
/// is the text of its manifest, which was checked: what it adds is taken from it
/// as it stands, so that Settings reads what was signed.
///
/// # Errors
///
/// When the text is no object of JSON.
pub fn document(
    manifest: &[u8],
    (id, maker): (&str, u32),
    values: &Values,
    fixed: Option<&str>,
) -> Result<String, String> {
    let mut manifest: Value = serde_json::from_slice(manifest).map_err(|why| why.to_string())?;
    let mut take = |key: &str| manifest.get_mut(key).map(Value::take).unwrap_or(json!({}));
    let translations = match take("translations") {
        Value::Object(all) => all
            .into_iter()
            .map(|(language, words)| {
                let its = |key: &str| words.get(key).cloned().unwrap_or(json!({}));
                (language, json!({"settings": its("settings"), "entries": its("entries")}))
            })
            .collect(),
        other => other,
    };
    let lines = |values: &BTreeMap<String, SettingValue>| {
        let line = |(key, value): (&String, &SettingValue)| (key.clone(), json!(value.to_line()));
        Value::Object(values.iter().map(line).collect())
    };
    let values: serde_json::Map<_, _> =
        values.iter().map(|(model, its)| (model.clone(), lines(its))).collect();
    let document = json!({
        "id": id,
        "maker": maker,
        "name": take("name"),
        "version": take("version"),
        "entries": take("entries"),
        "translations": translations,
        "values": values,
        "fixed": fixed,
    });
    Ok(document.to_string())
}

impl Adds {
    /// Reads a [`document`], and holds what it says to the forms again.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn of(document: &str) -> Result<Adds, String> {
        let mut root: Value = serde_json::from_str(document).map_err(|why| why.to_string())?;
        let mut take = |key: &str| root.get_mut(key).map_or_default(Value::take);
        let line = |value: Value| {
            serde_json::from_value::<Line>(value).map(|line| line.0).map_err(|why| why.to_string())
        };
        let (id, name, version) = (line(take("id"))?, line(take("name"))?, line(take("version"))?);
        check_full_id(&id)?;
        let maker = take("maker").as_u64().and_then(|maker| u32::try_from(maker).ok());
        let maker = maker.ok_or("the maker has no number")?;
        let entries: Entries =
            serde_json::from_value(take("entries")).map_err(|why| why.to_string())?;
        let translations =
            serde_json::from_value(take("translations")).map_err(|why| why.to_string())?;
        let said = take("values");
        let mut values = Values::new();
        for page in &entries.settings {
            for row in page.rows.iter().filter(|row| row.is_stored()) {
                let line = said[&page.model.0][&row.id().0].as_str();
                // One that the row does not take is as if it were not said.
                if let Some(value) = line.and_then(|line| row.value_of_line(line).ok()) {
                    values
                        .entry(page.model.0.clone())
                        .or_default()
                        .insert(row.id().0.clone(), value);
                }
            }
        }
        let fixed = take("fixed").as_str().map(|why| why.chars().take(WHY_MAX).collect());
        Ok(Adds { id, name, maker, version, entries, translations, values, fixed })
    }

    /// The name by which programs keep what the person said of it
    /// ([`said_of`], ADR 1291).
    #[must_use]
    pub fn said_id(&self) -> String {
        said_of(&self.id, self.maker)
    }

    /// Its pages in the first of `languages` that has each word.
    #[must_use]
    pub fn pages(&self, languages: &[&str]) -> Vec<SettingsPage> {
        let words = translations_for(&self.translations, languages);
        self.entries.settings.iter().map(|page| page.said_in(&words)).collect()
    }

    /// What its entry `entry`, such as `notices.done`, is called for a person
    /// who reads `languages`, the one they like best first: `name`, which the
    /// manifest has in English, where no translation says it.
    #[must_use]
    pub fn called<'a>(&'a self, entry: &str, name: &'a str, languages: &[&str]) -> &'a str {
        let words = translations_for(&self.translations, languages);
        words.iter().find_map(|its| its.entries.get(entry)).map_or(name, |line| &line.0)
    }
}

/// Reads bundled's answer to a [`request`], to its end.
///
/// # Errors
///
/// When `input` fails, when the answer is an `error`, with what it says, and
/// when it is no such answer. An app whose document cannot be read, as one of
/// a newer bundled may not, is left out.
pub fn read(input: &mut impl BufRead) -> io::Result<Vec<Adds>> {
    let (mut apps, mut bytes) = (Vec::new(), 0);
    while let Some(said) = line(input)? {
        let Some(length) = said.strip_prefix("document ") else {
            return ended(&said).map(|()| apps);
        };
        let text = text_of(input, length, DOCUMENT_MAX)?;
        bytes += text.len();
        if bytes > LIST_BYTES_MAX || apps.len() == APPS_MAX {
            return Err(bad(TOO_LONG));
        }
        apps.extend(Adds::of(&text).ok());
    }
    Err(bad("the list of what the apps add ends before its end"))
}

/// Reads what bundled says next to a [`follow_request`].
///
/// # Errors
///
/// When `input` fails or ended, when what comes is an `error`, with what it
/// says, and when it is no document.
pub fn next(input: &mut impl BufRead) -> io::Result<Adds> {
    let said = line(input)?.ok_or_else(|| bad("bundled closed the connection"))?;
    let Some(length) = said.strip_prefix("document ") else {
        return ended(&said).and(Err(bad("an answer that ends where more was to come")));
    };
    Adds::of(&text_of(input, length, DOCUMENT_MAX)?).map_err(bad)
}

/// The text of a document of `length` bytes, as its line says it, and of no
/// more than `most`.
pub(crate) fn text_of(input: &mut impl BufRead, length: &str, most: usize) -> io::Result<String> {
    let length: usize = length.parse().map_err(|_| bad("a document without its length"))?;
    if length > most {
        return Err(bad(TOO_LONG));
    }
    let mut text = vec![0; length];
    input.read_exact(&mut text)?;
    String::from_utf8(text).map_err(|_| bad("a document that is not text"))
}

/// Reads bundled's answer to a [`set_request`] or a [`press_request`], and to
/// a change of what an app may do ([`super::permitted`]).
///
/// # Errors
///
/// When `input` fails, and when it was not done, with why.
pub fn read_set(input: &mut impl BufRead) -> io::Result<()> {
    let said = line(input)?.ok_or_else(|| bad("bundled did not answer"))?;
    ended(&said)
}

/// What the last line of an answer says.
pub(crate) fn ended(said: &str) -> io::Result<()> {
    if said == "ok" || said.starts_with("ok ") {
        return Ok(());
    }
    match said.strip_prefix("error ") {
        Some(why) => Err(io::Error::other(super::field(why, LINE_MAX))),
        None => Err(bad("a line that ends no answer of bundled's")),
    }
}

/// The words of a [`set_request`] after its first, as bundled reads them: the
/// app's ID, the model, the key, and the value, which its row holds to what
/// it takes.
///
/// # Errors
///
/// What is wrong with the first three.
pub fn set_words<'a>(words: &[&'a str]) -> Result<[&'a str; 4], String> {
    let &[id, model, key, value] = words else {
        return Err("a setting is written with its app, its model, its key and a value".into());
    };
    check_full_id(id)?;
    // A key and a model are one word each, so neither leads out of a file or
    // a folder.
    for word in [model, key] {
        serde_json::from_value::<SettingId>(json!(word)).map_err(|why| why.to_string())?;
    }
    Ok([id, model, key, value])
}

/// The words of a [`press_request`] after its first, as bundled reads them.
///
/// # Errors
///
/// What is wrong with one of them.
pub fn press_words(words: &[&str]) -> Result<Pressed, String> {
    let &[id, page, row, command, serial] = words else {
        return Err("a press is said with its app, page, button, command and serial".into());
    };
    check_full_id(id)?;
    for word in [page, row] {
        serde_json::from_value::<SettingId>(json!(word)).map_err(|why| why.to_string())?;
    }
    serde_json::from_value::<ActionName>(json!(command)).map_err(|why| why.to_string())?;
    let serial = serial.parse().map_err(|_| "the serial of a press is a number".to_owned())?;
    let [id, page, row, command] = [id, page, row, command].map(str::to_owned);
    Ok(Pressed { id, page, row, command, serial })
}

#[cfg(test)]
mod tests;
