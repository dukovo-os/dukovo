// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's Git settings, read for an app that they allowed it
//! (`git.settings`): `~/.config/git/config`, then `~/.gitconfig`, and the
//! files that these include. The second says what wins, as in git.
//!
//! docd starts no git. `format` reads git's format and `files` follows its
//! includes as git does; where they cannot be sure to give what git gives,
//! they refuse. The value of a key that [`Settings`] has no place for is
//! dropped as it is read. A refusal has no text of a file in it, and nothing
//! here writes to the log.
//!
//! When an app is told that the settings cannot be read, `git config --list
//! --includes` in a terminal shows most often why.

use std::collections::HashSet;
use std::path::Path;

use file_work::git_settings::{
    ANSWER_MAX, RULES_MAX, Rule, Settings, Signing, SigningFormat, VALUE_MAX,
};
use manifest::unseen::hides_characters;

use files::{Setting, Values, plain};
use format::Value;

pub use files::{Files, Reads};

mod files;
mod format;

/// The settings cannot be read. Why is not said: it could only be said with
/// what the files hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

/// What is told of the settings of the person whose home is `home`. A person
/// who has none is told of as one whose files say nothing.
///
/// # Errors
///
/// As [`settings`]'s.
pub fn read(home: &Path) -> Result<Settings, Unreadable> {
    settings(&mut Files::new(home, &plain))
}

/// What is told of what `files` say.
///
/// # Errors
///
/// For a file that cannot be read or is not in git's format, and for more or
/// deeper files than are taken.
pub fn settings(files: &mut Files<'_>) -> Result<Settings, Unreadable> {
    let (usual, mut conditions) = files.values(None)?;
    let mut telling = Telling { left_out: 0 };
    let first = telling.rule("", &usual, &Values::default());
    let mut seen = HashSet::new();
    conditions.retain(|condition| seen.insert(condition.clone()));
    let (mut rules, mut looked_at) = (Vec::new(), 0);
    for condition in &conditions {
        let told = shown(condition).filter(|name| is_told(name));
        let Some(name) = told.filter(|_| looked_at < RULES_MAX) else {
            telling.left_out += 1;
            continue;
        };
        looked_at += 1;
        let (there, met) = files.values(Some(condition))?;
        // One in a file that this one includes holds only together with it,
        // which a rule of one condition cannot say.
        let within = met.into_iter().filter(|other| seen.insert(other.clone()));
        telling.left_out += u32::try_from(within.count()).unwrap_or(u32::MAX);
        let rule = telling.rule(name, &there, &usual);
        rules.extend((rule != Rule::new(name)).then_some(rule));
    }
    let mut settings = Settings {
        usual: first.identity,
        signs_commits: first.signs_commits,
        default_branch: first.default_branch,
        rules,
        left_out: telling.left_out,
    };
    while serde_json::to_vec(&settings).map_or(0, |json| json.len()) > ANSWER_MAX
        && settings.rules.pop().is_some()
    {
        settings.left_out += 1;
    }
    Ok(settings)
}

/// Whether an app is told of what holds under `condition`: it is of a kind
/// whose holding an app can judge, and has no password.
fn is_told(condition: &str) -> bool {
    match condition.split_once(':') {
        // Such a path begins at the folder of its file, which is not told.
        Some(("gitdir" | "gitdir/i", folder)) => !folder.starts_with("./"),
        Some(("hasconfig", rest)) => {
            rest.strip_prefix("remote.*.url:").is_some_and(has_no_password)
        }
        _ => false,
    }
}

/// Whether `address`, a pattern of a repository's addresses, has no place in
/// which a password or a token stands. The name that SSH signs in by is none.
fn has_no_password(address: &str) -> bool {
    let is_of_a_name = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let (is_ssh, rest) = match address.split_once("://") {
        Some((scheme, rest)) => (scheme == "ssh", rest),
        None => (true, address),
    };
    let has_secret = match rest.rsplit_once('@') {
        Some((name, _)) => !is_ssh || name.contains(|c: char| !is_of_a_name(c)),
        None => false,
    };
    // A `?` is a pattern's any character too, and a `=` tells a query.
    !has_secret && !rest.contains('=')
}

/// `text` as it is told: it is short, is UTF-8, and has nothing that a person
/// would not see.
fn shown(text: &[u8]) -> Option<&str> {
    let text = str::from_utf8(text).ok()?;
    (text.len() <= VALUE_MAX && !hides_characters(text)).then_some(text)
}

/// Turns what the files say into what is told.
struct Telling {
    /// How many values and rules were not told.
    left_out: u32,
}

impl Telling {
    /// The rule for `condition`, where the files say `there`: what they do
    /// not say where only `usual` holds.
    fn rule(&mut self, condition: &str, there: &Values, usual: &Values) -> Rule {
        let differs = |setting| there.of(setting).filter(|value| usual.of(setting) != Some(value));
        let mut rule = Rule::new(condition);
        rule.identity.name = self.told(differs(Setting::Name), text);
        rule.identity.email = self.told(differs(Setting::Email), text);
        // The key and its format are one thing.
        if differs(Setting::SigningKey).or(differs(Setting::SigningFormat)).is_some() {
            let format = there.of(Setting::SigningFormat);
            rule.identity.signing =
                self.told(there.of(Setting::SigningKey), |key| signing(key, format));
        }
        rule.signs_commits = self.told(differs(Setting::SignsCommits), yes_or_no);
        rule.default_branch = self.told(differs(Setting::DefaultBranch), text);
        rule
    }

    /// What `read` makes of a value, if there is one.
    fn told<T>(
        &mut self,
        value: Option<&Value>,
        read: impl FnOnce(&Value) -> Option<T>,
    ) -> Option<T> {
        let told = read(value?);
        self.left_out += u32::from(told.is_none());
        told
    }
}

fn text(value: &Value) -> Option<String> {
    let Value::Text(text) = value else { return None };
    shown(text).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// git's reading of a yes or no.
fn yes_or_no(value: &Value) -> Option<bool> {
    let text = match value {
        Value::Bare => return Some(true),
        Value::Text(text) => text.to_ascii_lowercase(),
        Value::Unsure => return None,
    };
    match &text[..] {
        b"true" | b"yes" | b"on" | b"1" => Some(true),
        b"false" | b"no" | b"off" | b"0" | b"" => Some(false),
        _ => None,
    }
}

fn signing(key: &Value, format: Option<&Value>) -> Option<Signing> {
    let format = match format {
        None => SigningFormat::Openpgp,
        Some(Value::Text(format)) => match &format[..] {
            b"openpgp" => SigningFormat::Openpgp,
            b"ssh" => SigningFormat::Ssh,
            b"x509" => SigningFormat::X509,
            _ => return None,
        },
        Some(Value::Bare | Value::Unsure) => return None,
    };
    let key = text(key)?;
    let key = if names_a_key(&key) { key } else { public_half(&key)?.to_owned() };
    Some(Signing { format, key })
}

/// Whether `key` is the path of a key's file or the ID of a key, as GnuPG
/// takes one.
fn names_a_key(key: &str) -> bool {
    if key.starts_with('/') || key.starts_with("~/") {
        return true;
    }
    let id = key.strip_suffix('!').unwrap_or(key);
    let id = id.strip_prefix("0x").unwrap_or(id);
    matches!(id.len(), 8 | 16 | 32 | 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

/// The public half of an SSH key that `key` is, without the words behind it:
/// they say most often on whose computer it was made.
fn public_half(key: &str) -> Option<&str> {
    let end = key.match_indices(' ').nth(1).map_or(key.len(), |(at, _)| at);
    let key = &key[..end];
    let (kind, half) = key.strip_prefix("key::").unwrap_or(key).split_once(' ')?;
    let kinds = ["ssh-", "ecdsa-sha2-", "sk-ssh-", "sk-ecdsa-"];
    let is_public = kinds.iter().any(|start| kind.starts_with(start))
        && half.starts_with("AAAA")
        && half.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c));
    is_public.then_some(key)
}

#[cfg(test)]
mod tests;
