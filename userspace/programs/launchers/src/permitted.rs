// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's apps may do, as Settings asks bundled(8) for it and
//! changes it (ADR 1270).
//!
//! `app-permissions` answers with one `document` that has every app with each
//! permission its manifest asks for ([`Permitted`]), and `ok`. With `follow`
//! the connection stays open, and the document comes again each time it is
//! another ([`next`]). `give-permission` gives an app back what the person had
//! refused it or taken back, `take-permission` takes one permission from one
//! app or from every app, and `take-back-idle` says whether an app that nobody
//! opens loses what it was allowed. Each of the three is answered with `ok`, or
//! with `error` and why ([`super::adds::read_set`]).
//!
//! bundled takes all of them from Settings alone, and gives a permission only
//! where the window server saw the person press for it.

use std::io::{self, BufRead};

use manifest::bundle::permissions::find;
use manifest::bundle::{Line, check_full_id, check_id};
use serde_json::{Value, json};

use super::adds::{ended, text_of};
use super::{bad, line};

/// The first word of a [`request`].
pub const ASK: &str = "app-permissions";
/// The first word of a [`Give`]'s request.
pub const GIVE: &str = "give-permission";
/// The first word of a [`Take`]'s request.
pub const TAKE: &str = "take-permission";
/// The first word of an [`idle_request`].
pub const IDLE: &str = "take-back-idle";

/// The most apps that a document has. bundled leaves out what is beyond it and
/// logs that.
pub const APPS_MAX: usize = 512;

/// The longest document: some kilobytes for each of so many apps.
pub const DOCUMENT_MAX: usize = 4 << 20;

/// The most words of one permission: folders, and the IDs of other apps.
const WORDS_MAX: usize = 256;

/// Where an app stands with a permission that its manifest asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It has it by being installed: the person said nothing of it.
    Installed,
    /// The person allowed it.
    Allowed,
    /// The person allowed it until the app closes or the session locks.
    Once,
    /// The person said no, or took it back.
    Refused,
    /// The person was not asked yet, or is asked each time.
    NotAsked,
}

impl Stands {
    /// Every one.
    pub const ALL: [Stands; 5] =
        [Stands::Installed, Stands::Allowed, Stands::Once, Stands::Refused, Stands::NotAsked];

    /// Its word in a document.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Stands::Installed => "installed",
            Stands::Allowed => "allowed",
            Stands::Once => "once",
            Stands::Refused => "refused",
            Stands::NotAsked => "not-asked",
        }
    }

    /// Whether the app may.
    #[must_use]
    pub const fn gives(self) -> bool {
        matches!(self, Stands::Installed | Stands::Allowed | Stands::Once)
    }
}

/// A permission that an app's manifest asks for. A day is as `2026-12-29`, by
/// the clock and the zone of the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission {
    /// Its name in the list ([`manifest::bundle::permissions::LIST`]).
    pub name: String,
    /// Where it stands.
    pub stands: Stands,
    /// The folders with what the app may do there, as `music=read`, or the IDs
    /// of other apps: those it has, or those it asks for where it has none.
    pub words: Vec<String>,
    /// Why the app asks, in its own words.
    pub why: Option<String>,
    /// The day of the person's yes or no, where that is kept.
    pub since: Option<String>,
    /// The day the app last used it. Only what is asked for while an app runs
    /// is counted.
    pub used: Option<String>,
    /// Whether the app runs and has it from its start, so that it closes if
    /// this is taken back at once.
    pub closes: bool,
    /// Whether it was taken back, and the app that runs has it until it closes.
    pub keeps: bool,
    /// Why nobody can give it, where that is so.
    pub fixed: Option<String>,
}

/// An app, with what its manifest asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its full ID, which a change names it by.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// Whether it runs now.
    pub runs: bool,
    /// The day the person last opened it.
    pub opened: Option<String>,
    /// What it asks for, in the order of the list. It is empty for an app that
    /// asks for nothing.
    pub permissions: Vec<Permission>,
}

/// What the person's apps may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permitted {
    /// The apps, by their IDs.
    pub apps: Vec<App>,
    /// Whether an app that nobody opened for 90 days loses what it was allowed
    /// while it ran.
    pub takes_back_idle: bool,
}

/// The request for all of it, and again each time it is another with `follow`,
/// with its newline.
#[must_use]
pub fn request(follow: bool) -> String {
    let follow = if follow { "\tfollow" } else { "" };
    format!("{ASK}{follow}\n")
}

/// A permission that the person gives back to an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Give {
    /// The app's full ID.
    pub id: String,
    /// The permission's name.
    pub permission: String,
    /// The [`Permission::words`] that the person saw. An update may ask for
    /// more since, and a press is for what they saw.
    pub words: Vec<String>,
    /// The serial of the event that Settings was told of the press by, 0 for
    /// an act that reaches a program as no event.
    pub serial: u32,
}

/// When a permission that an app has from its start ends for one that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// At once, for which the app is closed.
    Now,
    /// As the app closes.
    AsItCloses,
}

/// A permission that the person takes back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take {
    /// The permission's name.
    pub permission: String,
    /// When it ends for an app that runs. What is asked for while an app runs
    /// ends at once either way, and the app goes on.
    pub when: When,
    /// The full ID of the app, or none for every app that has it.
    pub id: Option<String>,
}

fn name(word: &str) -> Result<String, String> {
    find(word).map(|its| its.name.to_owned()).ok_or_else(|| "no such permission".into())
}

/// The number of an event, as the words of a request have it.
fn serial(word: &str) -> Result<u32, String> {
    word.parse().map_err(|_| "the serial of a press is a number".into())
}

/// Checks that `words` are such as a manifest's folders and apps make.
fn checked(words: Vec<String>) -> Result<Vec<String>, String> {
    let is_folder = |word: &str| {
        let (name, access) = word.split_once('=')?;
        let letter = |byte: u8| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte);
        let named = (1..=64).contains(&name.len()) && name.bytes().all(letter);
        (named && matches!(access, "read" | "read-write")).then_some(())
    };
    if words.len() > WORDS_MAX {
        return Err("a permission with too many words".into());
    }
    match words.iter().find(|word| is_folder(word).is_none() && check_id(word).is_err()) {
        Some(word) => Err(format!("{word:?} is neither a folder nor an app")),
        None => Ok(words),
    }
}

impl Give {
    /// The request, with its newline.
    #[must_use]
    pub fn request(&self) -> String {
        let Give { id, permission, words, serial } = self;
        let words = if words.is_empty() { "-".into() } else { words.join(",") };
        format!("{GIVE}\t{id}\t{permission}\t{words}\t{serial}\n")
    }

    /// The words of a request after its first, as bundled reads them.
    ///
    /// # Errors
    ///
    /// What is wrong with one of them.
    pub fn read(words: &[&str]) -> Result<Give, String> {
        let &[id, permission, given, at] = words else {
            return Err("a permission is given with its app, name, words and serial".into());
        };
        check_full_id(id)?;
        let given =
            if given == "-" { Vec::new() } else { given.split(',').map(Into::into).collect() };
        let (permission, words) = (name(permission)?, checked(given)?);
        Ok(Give { id: id.to_owned(), permission, words, serial: serial(at)? })
    }
}

impl Take {
    /// The request, with its newline.
    #[must_use]
    pub fn request(&self) -> String {
        let when = match self.when {
            When::Now => "now",
            When::AsItCloses => "closes",
        };
        let id = self.id.as_deref().unwrap_or("-");
        format!("{TAKE}\t{}\t{when}\t{id}\n", self.permission)
    }

    /// The words of a request after its first, as bundled reads them.
    ///
    /// # Errors
    ///
    /// What is wrong with one of them.
    pub fn read(words: &[&str]) -> Result<Take, String> {
        let &[permission, when, id] = words else {
            return Err("a permission is taken back with its name, a time and an app".into());
        };
        let when = match when {
            "now" => When::Now,
            "closes" => When::AsItCloses,
            _ => return Err(format!("{when:?} is neither now nor closes")),
        };
        let id = if id == "-" { None } else { Some(check_full_id(id).map(|()| id.to_owned())?) };
        Ok(Take { permission: name(permission)?, when, id })
    }
}

/// The request that an app which nobody opened for 90 days loses what it was
/// allowed while it ran, or with `on` off that it does not, with its newline.
/// `serial` is as in a [`Give`].
#[must_use]
pub fn idle_request(on: bool, serial: u32) -> String {
    format!("{IDLE}\t{}\t{serial}\n", if on { "on" } else { "off" })
}

/// The words of an [`idle_request`] after its first, as bundled reads them.
///
/// # Errors
///
/// What is wrong with one of them.
pub fn idle_words(words: &[&str]) -> Result<(bool, u32), String> {
    match words {
        ["on", at] => Ok((true, serial(at)?)),
        ["off", at] => Ok((false, serial(at)?)),
        _ => Err("what idle apps lose is on or off, with the serial of the press".into()),
    }
}

/// `value` as a day, if it is one.
fn day(value: &Value) -> Option<String> {
    let day = value.as_str()?;
    let digit = |(at, byte): (usize, u8)| match at {
        4 | 7 => byte == b'-',
        _ => byte.is_ascii_digit(),
    };
    (day.len() == 10 && day.bytes().enumerate().all(digit)).then(|| day.to_owned())
}

/// `value` as what a manifest says on one line.
fn said(value: &Value) -> Option<String> {
    serde_json::from_value::<Line>(value.clone()).ok().map(|line| line.0)
}

impl Permission {
    fn json(&self) -> Value {
        let Permission { name, words, why, since, used, closes, keeps, fixed, .. } = self;
        let stands = self.stands.word();
        json!({
            "name": name, "stands": stands, "words": words, "why": why, "since": since,
            "used": used, "closes": closes, "keeps": keeps, "fixed": fixed,
        })
    }

    /// Reads one. A permission that this list does not have, or that stands as
    /// nobody knows, is none.
    fn of(value: &Value) -> Option<Permission> {
        let stands = value["stands"].as_str()?;
        let words = value["words"].as_array()?.iter();
        let words: Vec<String> =
            words.map(|word| Some(word.as_str()?.to_owned())).collect::<Option<_>>()?;
        Some(Permission {
            name: name(value["name"].as_str()?).ok()?,
            stands: Stands::ALL.into_iter().find(|one| one.word() == stands)?,
            words: checked(words).ok()?,
            why: said(&value["why"]),
            since: day(&value["since"]),
            used: day(&value["used"]),
            closes: value["closes"].as_bool()?,
            keeps: value["keeps"].as_bool()?,
            fixed: said(&value["fixed"]),
        })
    }
}

impl App {
    fn json(&self) -> Value {
        let App { id, name, runs, opened, permissions } = self;
        let permissions: Vec<Value> = permissions.iter().map(Permission::json).collect();
        json!({
            "id": id, "name": name, "runs": runs, "opened": opened, "permissions": permissions,
        })
    }

    fn of(value: &Value) -> Option<App> {
        let id = value["id"].as_str().filter(|id| check_full_id(id).is_ok())?;
        let permissions = value["permissions"].as_array()?.iter();
        Some(App {
            id: id.to_owned(),
            name: said(&value["name"])?,
            runs: value["runs"].as_bool()?,
            opened: day(&value["opened"]),
            permissions: permissions.filter_map(Permission::of).collect(),
        })
    }
}

impl Permitted {
    /// The document, and how many of the apps it has no room for: those with
    /// the last IDs.
    #[must_use]
    pub fn document(&self) -> (String, usize) {
        // What stands around the apps, and a comma for each.
        let mut bytes = 128;
        let mut apps = Vec::new();
        for app in self.apps.iter().take(APPS_MAX) {
            let app = app.json();
            bytes += app.to_string().len() + 1;
            if bytes > DOCUMENT_MAX {
                break;
            }
            apps.push(app);
        }
        let left_out = self.apps.len() - apps.len();
        let document = json!({ "takes-back-idle": self.takes_back_idle, "apps": apps });
        (document.to_string(), left_out)
    }

    /// Reads a document. What does not read of it is left out, as a newer
    /// bundled may say more.
    ///
    /// # Errors
    ///
    /// When it is no such document.
    pub fn of(document: &str) -> Result<Permitted, String> {
        let root: Value = serde_json::from_str(document).map_err(|why| why.to_string())?;
        let apps = root["apps"].as_array().ok_or("a document without its apps")?;
        let takes_back_idle = root["takes-back-idle"]
            .as_bool()
            .ok_or("whether idle apps lose anything is not said")?;
        let apps = apps.iter().take(APPS_MAX).filter_map(App::of).collect();
        Ok(Permitted { apps, takes_back_idle })
    }
}

/// Reads what bundled says next to a [`request`]: the one document of a plain
/// one, and each of one that follows.
///
/// # Errors
///
/// When `input` fails or ended, when what comes is an `error`, with what it
/// says, and when it is no document.
pub fn next(input: &mut impl BufRead) -> io::Result<Permitted> {
    let said = line(input)?.ok_or_else(|| bad("bundled closed the connection"))?;
    let Some(length) = said.strip_prefix("document ") else {
        return ended(&said).and(Err(bad("an answer without what the apps may do")));
    };
    Permitted::of(&text_of(input, length, DOCUMENT_MAX)?).map_err(bad)
}

#[cfg(test)]
mod tests;
