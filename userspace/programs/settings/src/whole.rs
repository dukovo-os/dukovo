// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings of the whole computer that an AI client may change, by the
//! keys that authd(8) lists them by (ADR 1272): what each is now, what a
//! client writes for it, and whether the computer has what it names.
//!
//! The rows of the pages say which there are, with [`Row::for_everyone`], and
//! `ai/classes.txt` lists them. Each is read from the file in which the
//! system keeps it, which takes no time worth a thread: the pages, which ask
//! the system's programs, wait for those apart. authd reads the old value for
//! its prompt itself, so a wrong one here is told to the client alone.
//!
//! [`Row::for_everyone`]: crate::rows::Row::for_everyone

use std::path::{Path, PathBuf};
use std::{fs, io};

use dukui::{Text, t};
use file_versions::Settings as Copies;
use settings_file::lately::{OfComputer, Who, note_computer};
use settings_file::region;
use sysapi::process::kill;

use crate::ai::Can;
use crate::computer::{Computer, Outcome};
use crate::store::Store;
use crate::{change, host};

/// The most bytes of session.toml(5) that are read, far more than it has.
const SESSION_MOST: u64 = 256 * 1024;

/// The keys of session.toml(5) among these, behind `power.`, with what
/// sessiond(8) has without them.
const SESSION: [(&str, &str); 8] = [
    ("battery-critical-does", "shut-down"),
    ("lid-close", "sleep"),
    ("lid-close-on-battery", "sleep"),
    ("power-button", "shut-down"),
    ("screen-off", "600"),
    ("screen-off-on-battery", "300"),
    ("sleep", "off"),
    ("sleep-on-battery", "900"),
];

/// The layout that the setting at `file` names, or the one as built.
pub(crate) fn layout_in(file: &Path) -> String {
    let text = fs::read_to_string(file).ok();
    text.and_then(|text| keymap::layout_setting(&text).ok())
        .unwrap_or_else(|| keymap::DEFAULT.to_owned())
}

/// What the setting `key` is on `computer`, as a plan for authd(8) writes it;
/// none where that cannot be read.
pub(crate) fn now(computer: &Computer, key: &str) -> Option<String> {
    match key {
        "copies.daily" => {
            Copies::read_at(&computer.snap).ok().map(|copies| copies.rule.daily.to_string())
        }
        "copies.weekly" => {
            Copies::read_at(&computer.snap).ok().map(|copies| copies.rule.weekly.to_string())
        }
        "keyboard.layout" => Some(layout_in(&computer.keyboard)),
        "reader.rate" => Some(host::voice(computer).rate.to_string()),
        "reader.voice" => Some(host::voice(computer).name),
        "time.automatic" => Some(sets_the_clock(&computer.timed).to_string()),
        "time.zone" => region::zone_of(&computer.localtime),
        _ => session(&computer.session_settings, key.strip_prefix("power.")?),
    }
}

/// Whether timed(8) runs, which writes its process number to `file` and keeps
/// the clock from the network while it does.
fn sets_the_clock(file: &Path) -> bool {
    let number = fs::read_to_string(file).ok().and_then(|text| text.trim().parse().ok());
    // It may not be signaled by a person, and is there all the same.
    let gone = |error: io::Error| error.raw_os_error() == Some(libc::ESRCH);
    number.is_some_and(|number| !kill(number, 0).is_err_and(gone))
}

/// What the session.toml(5) at `file` has for `key`.
fn session(file: &Path, key: &str) -> Option<String> {
    let (_, built) = SESSION.iter().find(|(its, _)| *its == key)?;
    let text = match settings_file::read_within(file, SESSION_MOST) {
        Ok(text) => text.unwrap_or_default(),
        Err(_) => return None,
    };
    let table: toml::Table = text.parse().ok()?;
    Some(match table.get(key) {
        Some(toml::Value::Integer(0)) => "off".to_owned(),
        Some(toml::Value::Integer(seconds)) => seconds.to_string(),
        Some(toml::Value::String(word)) => word.clone(),
        _ => (*built).to_owned(),
    })
}

/// Whether `value` of the setting `key` is one that `computer` has, where only
/// it knows: a person is asked for no password for a time zone that there is
/// none of.
pub(crate) fn has(computer: &Computer, key: &str, value: &str) -> bool {
    match key {
        "keyboard.layout" => keymap::load(value).is_ok(),
        // A folder of the database is no zone.
        "time.zone" => computer.zoneinfo.join(value).is_file(),
        _ => true,
    }
}

/// Settings of the whole computer that are about to change, or just did, with
/// what each was until then, for the person's notes ("Changed lately").
#[derive(Clone, Debug, PartialEq)]
pub struct Changing {
    home: PathBuf,
    who: Who,
    settings: Vec<OfComputer>,
}

/// `settings` of the computer of `store`, each by its key and what it is to be,
/// with what it is now.
pub(crate) fn with_now(
    store: &Store,
    settings: impl IntoIterator<Item = (String, String)>,
) -> Vec<OfComputer> {
    let of =
        |(key, to): (String, String)| OfComputer { from: now(store.computer(), &key), key, to };
    settings.into_iter().map(of).collect()
}

impl Changing {
    /// `settings` of the computer of `store`, which `who` changes.
    pub(crate) fn new(store: &Store, who: Who, settings: Vec<OfComputer>) -> Changing {
        Changing { home: store.home().to_owned(), who, settings }
    }

    /// The same, which the person changes with an administrator's yes. Their
    /// own, if they are one: the system asks an administrator for their own
    /// password, and everybody else for an administrator's.
    pub(crate) fn by_administrator(
        store: &Store,
        settings: impl IntoIterator<Item = (String, String)>,
    ) -> Changing {
        let is_person = store.computer().is_administrator(sysapi::process::uid());
        Changing::new(store, Who::Administrator { is_person }, with_now(store, settings))
    }

    /// Does `work`, which makes the change, and notes it if it was made. It
    /// waits, so it is for a thread that does not draw.
    pub(crate) fn made_by(&self, work: impl FnOnce() -> Outcome) -> Outcome {
        let outcome = work();
        if outcome == Outcome::Done {
            self.note();
        }
        outcome
    }

    /// Notes the change, which was made. It waits for the disk.
    pub(crate) fn note(&self) {
        let Changing { home, who, settings } = self;
        // The change is made. That it is not in the list is for the log.
        if let Err(why) = note_computer(home, who, change::now(), settings) {
            eprintln!("settings: the change was not noted: {why}");
        }
    }
}

/// What the layout of the keyboard can be.
pub(crate) fn layouts_can() -> Can {
    let built: Vec<&str> = keymap::LAYOUTS.iter().map(|(name, _)| *name).collect();
    let said = |name: &str| {
        let layout = keymap::load(name).ok();
        Text::data(&layout.map_or_else(|| name.to_owned(), |layout| layout.name))
    };
    Can::Name { such: built.join(", "), said }
}

/// What the time zone can be.
pub(crate) fn zones_can() -> Can {
    Can::Name { such: "a time zone, such as Europe/Berlin".to_owned(), said: Text::data }
}

/// A time of `seconds` in words; 0 is never.
pub(crate) fn after(seconds: u64) -> Text {
    match seconds {
        0 => t!("never"),
        seconds if seconds % 3600 == 0 => t!("after-hours", hours = seconds / 3600),
        seconds if seconds % 60 == 0 => t!("after-minutes", minutes = seconds / 60),
        seconds => t!("after-seconds", seconds = seconds),
    }
}

#[cfg(test)]
mod tests;
