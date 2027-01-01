// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Changed lately": what was changed in the last 30 days, when, by whom, and
//! from what to what, in the words of the pages.
//!
//! [`lines`] makes a line of each noted change of the [`Store`], the newest
//! first, for the page that lists them. [`Line::put_back`] is the command of
//! its button. The notes are `settings_file::lately`'s: whoever writes a file
//! notes it. A line without a name is a change that nobody noted, such as one
//! made in an editor, and says so. Two settings stand in no file: the services
//! that keep them say who changed them last (`pages::services`).

use dukui::{Text, t};
use serde_json::Value;
use settings_file::lately::{COMPUTER, Changed, Note, Who};
use supplies::mode::Mode;

use crate::ai::{Can, Setting, settings};
use crate::key::Key;
use crate::pages::{PAGES, Page};
use crate::store::{Store, StoreCommand};

/// One change, as the person reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its number, the newest of those it is made of.
    pub number: u64,
    /// The numbers of the others that a client made in the same go.
    pub others: Vec<u64>,
    /// When it was made, in seconds since 1970.
    pub at: u64,
    /// Who made it, in words.
    pub who: Text,
    /// The key of the AI client that did, if one did (`actions::page`).
    pub client: Option<String>,
    /// The icon that says who did it, or else which page it is of.
    pub icon: &'static str,
    /// What was changed.
    pub what: Vec<What>,
    /// Whether [`Line::put_back`] would put any of it back.
    pub can_go_back: bool,
    /// Whether it is the whole computer's, which an administrator changes on
    /// its page.
    pub of_computer: bool,
    /// The service that keeps the setting and puts it back itself, for one
    /// that stands in no file. Such a line has no number.
    pub service: Option<Service>,
}

/// A service that keeps who changed a setting of its own last, and what puts
/// that back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// sessiond(8), the power mode: the one before.
    PowerMode(Mode),
    /// notifyd(8), do not disturb, which knows what was before.
    DoNotDisturb,
}

/// One setting that was changed.
#[derive(Clone, Debug, PartialEq)]
pub struct What {
    /// What its page calls it, or its name in the file if no page has it.
    pub title: Text,
    /// The ID of its page, if one has it.
    pub page: Option<&'static str>,
    /// What it was and what it is, or that it was changed, where no words say
    /// what it is.
    pub words: Text,
}

impl Line {
    /// Puts it back: each setting that nobody changed since gets what it had.
    #[must_use]
    pub fn put_back(&self) -> StoreCommand {
        StoreCommand::PutBack(self.numbers())
    }

    /// The numbers of all that it is made of, the newest first.
    pub(crate) fn numbers(&self) -> Vec<u64> {
        std::iter::once(self.number).chain(self.others.clone()).collect()
    }
}

/// The setting that the key `path` of `file` is, if a page sets it.
pub(crate) fn setting_of<'a>(
    all: &'a [Setting],
    file: &str,
    path: &[String],
) -> Option<(&'a Setting, Key)> {
    let is = |key: Key| {
        let (group, name) = key.path();
        key.file().name() == file && group.into_iter().chain([name]).eq(path)
    };
    all.iter().find_map(|its| its.key.filter(|key| is(*key)).map(|key| (its, key)))
}

/// What `values` of a setting are in effect: where the person's file had
/// none, the system's value held.
pub(crate) fn in_effect(
    store: &Store,
    key: Key,
    values: &(Option<Value>, Option<Value>),
) -> (Value, Value) {
    let of = |value: &Option<Value>| value.clone().unwrap_or_else(|| store.built(key));
    (of(&values.0), of(&values.1))
}

/// What a page calls the row that changes `file`'s key `path` by an element of
/// its own.
fn page_of(file: &str, path: &[String]) -> Option<(Text, &'static str)> {
    PAGES.iter().find_map(|page| {
        let has = |key: &Key| {
            let (group, name) = key.path();
            key.file().name() == file && group.into_iter().chain([name]).eq(path)
        };
        let rows = (page.rows)();
        let row = rows.iter().find(|row| row.keys().iter().any(has))?;
        Some((row.title().unwrap_or_else(|| (page.title)()), page.id))
    })
}

/// A setting of the whole computer that changed, whose values are words.
fn of_computer(all: &[Setting], changed: &Changed) -> Option<What> {
    let its = all.iter().find(|its| its.whole && changed.key == [&*its.name])?;
    let said =
        |value: &Option<Value>| Some(its.can.said(&its.can.read(None, value.as_ref()?.as_str()?)?));
    let values = changed.values.as_ref();
    let from_to = values.and_then(|(from, to)| Some((said(from)?, said(to)?)));
    let words = match from_to {
        Some((from, to)) => t!("client-from-to", from = from, to = to),
        None => t!("lately-something"),
    };
    Some(What { title: its.title.clone(), page: Some(its.page), words })
}

fn what(store: &Store, all: &[Setting], file: &str, changed: &Changed) -> What {
    if file == COMPUTER
        && let Some(what) = of_computer(all, changed)
    {
        return what;
    }
    if let Some((its, key)) = setting_of(all, file, &changed.key) {
        let words = match &changed.values {
            Some(values) if !matches!(its.can, Can::ByHand) => {
                let (from, to) = in_effect(store, key, values);
                t!("client-from-to", from = its.can.said(&from), to = its.can.said(&to))
            }
            _ => t!("lately-something"),
        };
        return What { title: its.title.clone(), page: Some(its.page), words };
    }
    let (title, page) = page_of(file, &changed.key).map_or_else(
        || (Text::data(&changed.key.join(".")), None),
        |(title, page)| (title, Some(page)),
    );
    What { title, page, words: t!("lately-something") }
}

fn client(who: &Who) -> Option<String> {
    if let Who::Client { key, .. } = who { Some(key.clone()) } else { None }
}

fn who(store: &Store, who: &Who) -> Text {
    match who {
        Who::Person => t!("lately-person"),
        Who::Client { name, .. } => Text::data(name),
        Who::App(id) => store.called(id),
        Who::Administrator { is_person: true } => t!("lately-as-administrator"),
        Who::Administrator { is_person: false } => t!("lately-administrator"),
        Who::Unknown => t!("lately-unknown"),
    }
}

/// The icon of a line: who did it, or else the page that was changed.
fn icon_of(who: &Who, page: Option<&'static str>) -> &'static str {
    match who {
        Who::Client { .. } => "starred",
        Who::Person => "avatar-default",
        Who::Administrator { .. } => "shield",
        Who::App(_) | Who::Unknown => {
            page.and_then(Page::named).map_or("preferences-system", |page| page.group.icon())
        }
    }
}

/// Whether a key of `note` still has what the note left. A setting of the whole
/// computer goes back on its page, where the system asks an administrator.
fn can_go_back(store: &Store, note: &Note) -> bool {
    note.file != COMPUTER
        && note.keys.iter().any(|changed| {
            let Some((_, left)) = &changed.values else { return false };
            store.has(note.file, &changed.key) == *left
        })
}

/// What was changed lately, the newest first.
#[must_use]
pub fn lines(store: &Store) -> Vec<Line> {
    let all = settings();
    let line = |note: &Note| {
        let what: Vec<What> =
            note.keys.iter().map(|changed| what(store, &all, note.file, changed)).collect();
        Line {
            number: note.number,
            others: Vec::new(),
            at: note.at,
            who: who(store, &note.who),
            client: client(&note.who),
            icon: icon_of(&note.who, what.first().and_then(|what| what.page)),
            what,
            can_go_back: can_go_back(store, note),
            of_computer: note.file == COMPUTER,
            service: None,
        }
    };
    let mut all: Vec<Line> = Vec::new();
    let mut before: Option<&Note> = None;
    for note in store.lately().notes().iter().rev() {
        let one = line(note);
        // One call of a client writes each file it changes, which makes a
        // note of each.
        let joins = before.is_some_and(|newer| newer.who.is_same_call(&note.who));
        before = Some(note);
        match all.last_mut() {
            Some(last) if joins => {
                last.others.push(one.number);
                last.what.extend(one.what);
                last.can_go_back |= one.can_go_back;
                last.of_computer &= one.of_computer;
            }
            _ => all.push(one),
        }
    }
    all
}

#[cfg(test)]
mod tests;
