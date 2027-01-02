// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a recording goes into its file.
//!
//! All of it is looked through twice. The first time finds out what must not
//! be there: secrets by the names of their fields and headers, the names of
//! accounts, addresses for mail, and words that look drawn by chance. The
//! second puts something else in the place of each, wherever it stands: in
//! JSON inside of a text, behind a `%` of an address and packed in base64
//! too. Then it is looked through once more, and where that still changes
//! something there is no file.
//!
//! Three things cannot be looked through, and there is no file with them
//! either: JSON that is none, a private key, and a page (HTML or XML) that
//! names a secret, which may stand anywhere in it.

use std::collections::BTreeSet;
use std::io;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dukui::Secret;
use serde_json::Value;

use super::names::Names;
use super::packed::{is_readable, packed_text, unescaped, unpacked, values_in};
use super::{Exchange, Tape};
use crate::headers::is_secret;

/// What stands in place of a secret.
const HIDDEN: &str = "hidden";

/// The fields of JSON whose value is the name of an account, or ends so.
const NAMES: [&str; 7] = ["login", "username", "user_name", "email", "mail", "nickname", "handle"];

/// The fields that hold a person's name when one of [`NAMES`] is beside them.
const NAMES_BESIDE: [&str; 7] = [
    "name",
    "full_name",
    "display_name",
    "displayname",
    "real_name",
    "author_name",
    "committer_name",
];

/// How the tokens of known makers begin.
const TOKENS: [&str; 26] = [
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "gloas-",
    "glrt-",
    "gldt-",
    "glptt-",
    "glcbt-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xapp-",
    "eyJ",
    "sk-",
    "sk_",
    "AKIA",
    "ASIA",
    "AIza",
    "ya29.",
    "npm_",
    "pypi-",
    "ATATT",
];

/// The fewest letters of a token behind its beginning.
const TOKEN: usize = 12;

/// The fewest letters of a word of small and large ones and digits that
/// looks drawn by chance. The digest of a commit has no large ones.
const BY_CHANCE: usize = 20;

/// The fewest letters of a secret that is looked for where it has no name:
/// shorter ones stand in many a text by chance. What a server gave is a
/// secret by its name alone, so it has to be longer.
const SENT: usize = 4;
const GIVEN: usize = 8;

/// How often what is packed is unpacked.
const DEEP: u32 = 3;

/// The text of a file with `exchanges`, in which are neither `secrets` nor
/// `names`.
pub(super) fn text_of(
    mut exchanges: Vec<Exchange>,
    secrets: &[Secret],
    names: &BTreeSet<String>,
) -> io::Result<String> {
    let mut found = Found { names: names.clone(), ..Found::default() };
    found.secrets.extend(secrets.iter().map(|secret| secret.expose_secret().to_owned()));
    found.secrets.retain(|secret| secret.len() >= SENT);
    for exchange in &mut exchanges {
        can_be_looked_through(exchange)?;
        texts_of(exchange).for_each(|text| found.look_at(text, DEEP));
    }
    let cleaner = Cleaner::new(found);
    for exchange in &mut exchanges {
        texts_of(exchange).for_each(|text| *text = cleaner.text(text, DEEP));
        let line = exchange.line();
        for text in texts_of(exchange) {
            if let Some(name) = cleaner.names.left_in(text) {
                return Err(refused(&format!("the name {name:?}")));
            }
            if cleaner.text(text, DEEP) != *text {
                return Err(refused(&format!("a secret in {line}")));
            }
        }
    }
    toml::to_string(&Tape { exchanges }).map_err(io::Error::other)
}

fn refused(what: &str) -> io::Error {
    io::Error::other(format!("{what} would be in the file"))
}

/// All texts of `exchange` that a server or a request made.
fn texts_of(exchange: &mut Exchange) -> impl Iterator<Item = &mut String> {
    let answer = &mut exchange.answer;
    [&mut exchange.address]
        .into_iter()
        .chain(exchange.asked.values_mut())
        .chain(answer.headers.values_mut())
        .chain(answer.body.as_mut())
}

/// Refuses an answer in which a secret could not be told from the rest.
fn can_be_looked_through(exchange: &Exchange) -> io::Result<()> {
    let Some(body) = &exchange.answer.body else { return Ok(()) };
    let kind = exchange.answer.headers.get("content-type").map_or("", String::as_str);
    let kind = kind.to_ascii_lowercase();
    let line = exchange.line();
    if kind.contains("json") && !body.trim().is_empty() && values_in(body).is_none() {
        return Err(io::Error::other(format!("the JSON of {line} cannot be looked through")));
    }
    if body.contains("PRIVATE KEY-----") {
        return Err(refused(&format!("a private key in {line}")));
    }
    let is_page = body.trim_start().starts_with('<') || kind.contains("html");
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let named = body.split(|c| !in_name(c)).find(|word| is_secret(word));
    match named.filter(|_| is_page) {
        Some(name) => Err(refused(&format!("a page with {name:?} in it, {line},"))),
        None => Ok(()),
    }
}

/// Whether the field `name` holds a secret. The kind of a token is none, and
/// an app reads it.
fn is_secret_field(name: &str) -> bool {
    is_secret(name) && !name.eq_ignore_ascii_case("token_type")
}

/// What must not be in the file.
#[derive(Default)]
struct Found {
    secrets: Vec<String>,
    names: BTreeSet<String>,
    by_chance: Vec<String>,
}

impl Found {
    fn look_at(&mut self, text: &str, deep: u32) {
        if let Some(values) = values_in(text).filter(|_| deep > 0) {
            return values.iter().for_each(|value| self.look_through(value, deep - 1));
        }
        if let Some(inner) = packed_text(text).filter(|_| deep > 0) {
            return self.look_at(&inner, deep - 1);
        }
        self.names.extend(mails_in(text));
        for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
            if is_by_chance(word) && !self.by_chance.iter().any(|known| known == word) {
                self.by_chance.push(word.to_owned());
            }
        }
    }

    fn look_through(&mut self, value: &Value, deep: u32) {
        match value {
            Value::String(text) => self.look_at(text, deep),
            Value::Array(all) => all.iter().for_each(|one| self.look_through(one, deep)),
            Value::Object(fields) => {
                let is_name = |name: &str| {
                    let name = name.to_ascii_lowercase();
                    NAMES.iter().any(|end| name.strip_suffix(end).is_some_and(ends_a_word))
                };
                let is_account = fields.keys().any(|name| is_name(name));
                for (name, value) in fields {
                    let is_beside = NAMES_BESIDE.contains(&&*name.to_ascii_lowercase());
                    let text = value.as_str().map(str::trim).filter(|text| !text.is_empty());
                    match text {
                        _ if is_secret_field(name) => self.keep_secret(value),
                        Some(text) if is_name(name) || is_account && is_beside => {
                            self.names.insert(text.to_owned());
                        }
                        _ => self.look_through(value, deep),
                    }
                }
            }
            _ => {}
        }
    }

    /// Every text of `value`, which has the name of a secret, is one wherever
    /// else it stands.
    fn keep_secret(&mut self, value: &Value) {
        match value {
            Value::String(text) if text.len() >= GIVEN => self.secrets.push(text.clone()),
            Value::Array(all) => all.iter().for_each(|one| self.keep_secret(one)),
            Value::Object(fields) => fields.values().for_each(|one| self.keep_secret(one)),
            _ => {}
        }
    }
}

/// Whether a name of a field that ends after `before` begins a word there.
fn ends_a_word(before: &str) -> bool {
    before.is_empty() || before.ends_with(['_', '-'])
}

/// Puts something else in the place of what must not be in the file.
struct Cleaner {
    secrets: Vec<String>,
    names: Names,
    by_chance: Vec<String>,
}

impl Cleaner {
    fn new(found: Found) -> Cleaner {
        let Found { mut secrets, names, by_chance } = found;
        // One may be in another.
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        Cleaner { secrets, names: Names::new(names), by_chance }
    }

    /// `text` as it may be in the file. What is packed in it is looked at as
    /// `deep` as this says.
    fn text(&self, text: &str, deep: u32) -> String {
        if let Some(mut values) = values_in(text).filter(|_| deep > 0) {
            values.iter_mut().for_each(|value| self.value(value, deep - 1));
            return values.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
        }
        if let Some(inner) = packed_text(text).filter(|_| deep > 0) {
            let clean = self.text(&inner, deep - 1);
            return if clean == inner { text.to_owned() } else { STANDARD.encode(clean) };
        }
        if self.is_behind_a_backslash(text) {
            return HIDDEN.to_owned();
        }
        let clean = self.secrets.iter().fold(text.to_owned(), |t, one| t.replace(one, HIDDEN));
        let clean = without_values(&without_passwords(&without_lines(&clean)));
        let clean = self.without_words_by_chance(&without_tokens(&clean));
        let clean = self.names.replaced(&clean);
        if deep == 0 { clean } else { self.without_packed(&clean, deep - 1) }
    }

    /// Whether a secret is in `text` as strings of JSON have it, and not as it
    /// is, so that nothing could be put in its place alone.
    fn is_behind_a_backslash(&self, text: &str) -> bool {
        let mut inner = text.to_owned();
        for _ in 0..DEEP {
            inner = unescaped(&inner);
            let holds = |secret: &String| inner.contains(secret) && !text.contains(secret);
            if self.secrets.iter().any(holds) {
                return true;
            }
        }
        false
    }

    fn value(&self, value: &mut Value, deep: u32) {
        match value {
            Value::String(text) => *text = self.text(text, deep),
            Value::Array(all) => all.iter_mut().for_each(|one| self.value(one, deep)),
            Value::Object(fields) => {
                let clean = std::mem::take(fields).into_iter().map(|(name, mut value)| {
                    if is_secret_field(&name) {
                        hide(&mut value);
                    } else {
                        self.value(&mut value, deep);
                    }
                    (self.text(&name, 0), value)
                });
                *fields = clean.collect();
            }
            _ => {}
        }
    }

    fn without_words_by_chance(&self, text: &str) -> String {
        each_word(
            text,
            |c| c.is_ascii_alphanumeric(),
            |word| {
                let known = || self.by_chance.iter().position(|known| known == word);
                // By numbers, as an app may tell things apart by them.
                is_by_chance(word)
                    .then(|| known().map_or(HIDDEN.to_owned(), |at| format!("{HIDDEN}-{}", at + 1)))
            },
        )
    }

    /// `text` without the words in which something is packed that must not
    /// be in the file.
    fn without_packed(&self, text: &str, deep: u32) -> String {
        let in_address = |c: char| !(c.is_whitespace() || "&#<>\"\\=?;,()'".contains(c));
        let text = each_word(text, in_address, |word| {
            if !word.contains('%') {
                return None;
            }
            let word = format!("={word}");
            let inner = url::form_urlencoded::parse(word.as_bytes()).next()?.1.into_owned();
            (self.text(&inner, deep) != inner).then(|| HIDDEN.to_owned())
        });
        let in_base64 = |c: char| c.is_ascii_alphanumeric() || "+/-_".contains(c);
        each_word(&text, in_base64, |word| {
            let holds = |bytes: Vec<u8>| {
                let inner = String::from_utf8_lossy(&bytes);
                if is_readable(&inner) {
                    self.text(&inner, deep) != inner
                } else {
                    self.secrets.iter().any(|secret| inner.contains(secret))
                }
            };
            unpacked(word).any(holds).then(|| HIDDEN.to_owned())
        })
    }
}

/// Replaces a secret, and keeps what says that there is none.
fn hide(value: &mut Value) {
    match value {
        Value::Null | Value::Bool(_) => {}
        Value::Number(_) => *value = 0.into(),
        _ => *value = HIDDEN.into(),
    }
}

/// `text` with what `change` makes of each of its words, which consist of the
/// characters `in_word`.
fn each_word(
    text: &str,
    in_word: impl Fn(char) -> bool,
    change: impl Fn(&str) -> Option<String>,
) -> String {
    let mut changed = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let start = rest.find(&in_word).unwrap_or(rest.len());
        changed.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !in_word(c)).unwrap_or(rest.len());
        let word = &rest[..end];
        match change(word).filter(|_| !word.is_empty()) {
            Some(other) => changed.push_str(&other),
            None => changed.push_str(word),
        }
        rest = &rest[end..];
    }
    changed
}

/// `text` without what stands behind the name of a secret in a line, as in
/// `password: ..` of a file of settings.
fn without_lines(text: &str) -> String {
    let line = |line: &str| -> Option<String> {
        let at = line.find([':', '='])?;
        let (name, value) = (line[..at].trim_end(), &line[at + 1..]);
        let is_apart = value.starts_with(char::is_whitespace) || name.len() < at;
        let name = name.rsplit(char::is_whitespace).next()?;
        let is_name = name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.\"'".contains(c));
        let hides = is_apart && is_name && is_secret_field(name) && !value.trim().is_empty();
        hides.then(|| format!("{} {HIDDEN}", &line[..=at]))
    };
    each_word(text, |c| !matches!(c, '\n' | '\r'), line)
}

/// `text` without the name and the password of an address, as in
/// `https://ada:..@example.org`.
fn without_passwords(text: &str) -> String {
    each_word(
        text,
        |c| !(c.is_whitespace() || "\"<>'".contains(c)),
        |word| {
            let (before, address) = word.split_once("://")?;
            let end = address.find(['/', '?', '#']).unwrap_or(address.len());
            let at = address[..end].rfind('@')?;
            Some(format!("{before}://{HIDDEN}{}", &address[at..]))
        },
    )
}

/// `text` without the values of parameters that are secrets, such as
/// `?token=..`: in an address, whole or not, in a link, in a form, or
/// anywhere in a sentence.
fn without_values(text: &str) -> String {
    let in_pair = |c: char| !(c.is_whitespace() || "&#<>\"\\".contains(c));
    each_word(text, in_pair, |pair| {
        let (name, value) = pair.split_once('=')?;
        let value = if is_secret_parameter(name) && !value.is_empty() {
            HIDDEN.to_owned()
        } else {
            // It may be an address itself.
            without_values(value)
        };
        Some(format!("{name}={value}"))
    })
}

/// Whether the parameter whose name ends `text`, which may begin with an
/// address, has a secret for its value.
fn is_secret_parameter(text: &str) -> bool {
    let name = text.rsplit(['?', '&', '#', ';']).next().unwrap_or(text);
    let name = url::form_urlencoded::parse(name.as_bytes()).next();
    name.is_some_and(|(name, _)| is_secret_field(&name) || name.eq_ignore_ascii_case("code"))
}

/// `text` without the words that look like tokens of a known maker.
fn without_tokens(text: &str) -> String {
    let in_token = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    each_word(text, in_token, |word| {
        let starts = |begin: &&str| {
            word.match_indices(*begin).any(|(at, _)| {
                let is_start = !word[..at].ends_with(|c: char| c.is_ascii_alphanumeric());
                is_start && word.len() - at - begin.len() >= TOKEN
            })
        };
        TOKENS.iter().any(starts).then(|| HIDDEN.to_owned())
    })
}

/// Whether `word` looks drawn by chance, and is not text in base64.
fn is_by_chance(word: &str) -> bool {
    let has = |kind: fn(&u8) -> bool| word.as_bytes().iter().any(kind);
    word.len() >= BY_CHANCE
        && has(u8::is_ascii_lowercase)
        && has(u8::is_ascii_uppercase)
        && has(u8::is_ascii_digit)
        && !unpacked(word).any(|bytes| std::str::from_utf8(&bytes).is_ok_and(is_readable))
}

/// The addresses for mail in `text`. `git@example.org` is how a server is
/// reached.
fn mails_in(text: &str) -> impl Iterator<Item = String> {
    let in_mail = |c: char| c.is_alphanumeric() || "._+-@".contains(c);
    text.split(move |c| !in_mail(c)).filter_map(|word| {
        let word = word.trim_matches(['.', '-', '_']);
        let (who, host) = word.split_once('@')?;
        (!who.is_empty() && who != "git" && host.contains('.') && !host.contains('@'))
            .then(|| word.to_owned())
    })
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;
