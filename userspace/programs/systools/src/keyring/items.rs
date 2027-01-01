// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Entries by what they are (ADR 0986): added with their details, listed
//! and shown. Nothing here writes a secret unless `--secret` asks for it.

use std::collections::BTreeMap;
use std::io::{self, IsTerminal, Write};

use accounts::item::{About, Kind};
use accounts::request::{self, Request};
use accounts::wipe;

use super::{Words, answered, checked, new_secret};
use crate::account::ask;
use crate::util::{self, Fail, fail, usage};

/// The entries' names with what is known of each, in order.
pub fn all() -> Result<Vec<(String, About)>, Fail> {
    let items = answered(ask(&Request::KeyringItems)?)?;
    let mut words = items.split('\t');
    let mut all = Vec::new();
    while let (Some(name), Some(about)) = (words.next(), words.next()) {
        // An entry a later release made, of a kind not known here, is
        // listed as a plain secret.
        all.push((name.to_owned(), About::parse(about).unwrap_or_default()));
    }
    Ok(all)
}

/// The entry `name`: what is known of it, and its secret. The caller wipes
/// the secret.
pub fn one(name: &str) -> Result<(About, Vec<u8>), Fail> {
    let item = answered(ask(&Request::KeyringItem { name: name.into() })?)?;
    let unread = || fail(format!("authd's answer about {name} does not read"));
    let (about, secret) = item.rsplit_once('\t').ok_or_else(unread)?;
    let secret = request::unhex(secret).ok_or_else(unread)?;
    Ok((About::parse(about).unwrap_or_default(), secret))
}

/// Refuses a name that an entry has already, for what makes a new one.
pub fn unused(name: &str) -> Result<(), Fail> {
    if all()?.iter().any(|(had, _)| had == name) {
        return Err(fail(format!(
            "your keyring has an entry {name} already: remove it first, or take another name"
        )));
    }
    Ok(())
}

/// Keeps the entry `name` of `kind` with `details`, and wipes `secret`.
pub fn keep(
    name: &str,
    kind: Kind,
    details: BTreeMap<String, String>,
    mut secret: Vec<u8>,
) -> Result<(), Fail> {
    let about = About { kind, details, ..About::default() };
    if let Err(why) = about.check() {
        wipe(&mut secret);
        return Err(fail(why));
    }
    let request = Request::KeyringItemSet { name: name.into(), about, secret: Some(secret) };
    answered(ask(&request)?)?;
    Ok(())
}

/// `keyring add KIND NAME`.
pub fn add(words: &Words) -> Result<i32, Fail> {
    let [kind, name] = words.operands("which kind, and which name?")?;
    let kind = kind_named(kind)?;
    if kind == Kind::SshKey {
        return Err(fail(
            "an SSH key is made with `keyring ssh new NAME` or added with `keyring ssh add FILE`"
                .into(),
        ));
    }
    let name = checked(name)?;
    unused(name)?;
    let mut secret = new_secret(&format!("Secret for {name}: "))?;
    if kind == Kind::OneTimeCode
        && let Err(why) = super::code::Otp::parse(&secret)
    {
        wipe(&mut secret);
        return Err(fail(format!("{why}; nothing kept")));
    }
    keep(name, kind, words.values.clone(), secret)?;
    Ok(0)
}

fn kind_named(word: &str) -> Result<Kind, Fail> {
    Kind::from_word(word).ok_or_else(|| {
        let words: Vec<&str> = Kind::words().collect();
        usage(format!("no kind is called {word}; the kinds are {}", words.join(", ")))
    })
}

/// `keyring list`: a name to a line, or all as JSON.
pub fn list(words: &Words) -> Result<i32, Fail> {
    let [] = words.operands("list takes no name")?;
    let kind = words.values.get("kind").map(|word| kind_named(word)).transpose()?;
    let json = words.given.contains("json");
    let mut out = io::stdout().lock();
    let failed = |err| util::failed(&"standard output", err);
    // The plain list asks what any release's authd answers.
    if kind.is_none() && !json {
        let names = answered(ask(&Request::KeyringList)?)?;
        for name in names.split('\t').filter(|name| !name.is_empty()) {
            writeln!(out, "{name}").map_err(failed)?;
        }
        return Ok(0);
    }
    let listed = all()?.into_iter().filter(|(_, about)| kind.is_none_or(|k| about.kind == k));
    if json {
        let entries: Vec<serde_json::Value> = listed.map(|(n, a)| entry_json(&n, &a)).collect();
        writeln!(out, "{}", serde_json::Value::Array(entries)).map_err(failed)?;
    } else {
        for (name, _) in listed {
            writeln!(out, "{name}").map_err(failed)?;
        }
    }
    Ok(0)
}

fn entry_json(name: &str, about: &About) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "kind": about.kind.word(),
        "details": about.details,
        "made": about.made,
        "changed": about.changed,
    })
}

/// A time in seconds since 1970 for a person; 0 is one nobody knows.
fn when(seconds: u64) -> String {
    match i64::try_from(seconds) {
        Ok(seconds) if seconds > 0 => util::local_time(seconds, "%Y-%m-%d %H:%M"),
        _ => "not known".into(),
    }
}

/// `text` without the characters that would move a terminal's cursor or
/// change what it shows: a detail may come from any program.
fn shown(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// `label` and the secret on a line. At a terminal a secret's control
/// characters, but for line ends, are not passed on.
fn write_secret(out: &mut impl Write, label: &str, secret: &[u8]) -> io::Result<()> {
    write!(out, "{label}")?;
    if io::stdout().is_terminal() {
        let mut bytes = secret.to_vec();
        for byte in &mut bytes {
            if byte.is_ascii_control() && *byte != b'\n' {
                *byte = b' ';
            }
        }
        out.write_all(&bytes)?;
        wipe(&mut bytes);
    } else {
        out.write_all(secret)?;
    }
    writeln!(out)
}

/// `keyring show NAME`.
pub fn show(words: &Words) -> Result<i32, Fail> {
    let name = words.name()?;
    let (about, mut secret) = one(name)?;
    let written = write_entry(name, &about, words.given.contains("secret").then_some(&secret));
    wipe(&mut secret);
    written.map_err(|err| util::failed(&"standard output", err))?;
    Ok(0)
}

fn write_entry(name: &str, about: &About, secret: Option<&Vec<u8>>) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "Name: {name}")?;
    writeln!(out, "Kind: {}", about.kind.word())?;
    for (word, value) in &about.details {
        writeln!(out, "{word}: {}", shown(value))?;
    }
    writeln!(out, "Made: {}", when(about.made))?;
    writeln!(out, "Changed: {}", when(about.changed))?;
    if !about.earlier.is_empty() {
        writeln!(out, "Earlier passwords: {}", about.earlier.len())?;
    }
    match secret {
        Some(secret) => write_secret(&mut out, "Secret: ", secret)?,
        None => writeln!(out, "Secret: shown with --secret")?,
    }
    out.flush()
}

/// `keyring history NAME`: a password's earlier ones, the last first.
pub fn history(words: &Words) -> Result<i32, Fail> {
    let name = words.name()?;
    let (about, mut secret) = one(name)?;
    wipe(&mut secret);
    if about.earlier.is_empty() {
        println!("{name} has no earlier password.");
        return Ok(0);
    }
    let mut out = io::stdout().lock();
    for earlier in &about.earlier {
        let until = format!("Until {}", when(earlier.until));
        let written = if words.given.contains("secret") {
            write_secret(&mut out, &format!("{until}: "), &earlier.secret)
        } else {
            writeln!(out, "{until} (shown with --secret)")
        };
        written.map_err(|err| util::failed(&"standard output", err))?;
    }
    Ok(0)
}
