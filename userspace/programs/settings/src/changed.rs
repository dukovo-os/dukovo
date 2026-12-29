// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Changed lately": what was changed in the last 30 days, when, by whom, and
//! from what to what, in the words of the pages.
//!
//! [`lines`] makes a line of each noted change of the [`Store`], the newest
//! first, for the page that lists them. [`Line::put_back`] is the command of
//! its button. The notes are `settings_file::lately`'s: whoever writes a file
//! notes it. A line without a name is a change that nobody noted, such as one
//! made in an editor, and says so.

use dukui::{Text, t};
use serde_json::Value;
use settings_file::lately::{Changed, Note, Who};

use crate::ai::{Can, Setting, settings};
use crate::key::Key;
use crate::pages::PAGES;
use crate::store::{Store, StoreCommand};

/// One change, as the person reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its number.
    pub number: u64,
    /// When it was made, in seconds since 1970.
    pub at: u64,
    /// Who made it, in words.
    pub who: Text,
    /// Whether an AI client did.
    pub by_client: bool,
    /// What was changed.
    pub what: Vec<What>,
    /// Whether [`Line::put_back`] would put any of it back.
    pub can_go_back: bool,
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
        StoreCommand::PutBack(vec![self.number])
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

fn what(store: &Store, all: &[Setting], file: &str, changed: &Changed) -> What {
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

fn who(store: &Store, who: &Who) -> Text {
    match who {
        Who::Person => t!("lately-person"),
        Who::Client { name, .. } => Text::data(name),
        Who::App(id) => store.called(id),
        Who::Administrator => t!("lately-administrator"),
        Who::Unknown => t!("lately-unknown"),
    }
}

/// Whether a key of `note` still has what the note left.
fn can_go_back(store: &Store, note: &Note) -> bool {
    note.keys.iter().any(|changed| {
        let Some((_, left)) = &changed.values else { return false };
        store.has(note.file, &changed.key) == *left
    })
}

/// What was changed lately, the newest first.
#[must_use]
pub fn lines(store: &Store) -> Vec<Line> {
    let all = settings();
    let line = |note: &Note| Line {
        number: note.number,
        at: note.at,
        who: who(store, &note.who),
        by_client: matches!(note.who, Who::Client { .. }),
        what: note.keys.iter().map(|changed| what(store, &all, note.file, changed)).collect(),
        can_go_back: can_go_back(store, note),
    };
    store.lately().notes().iter().rev().map(line).collect()
}

#[cfg(test)]
mod tests;
