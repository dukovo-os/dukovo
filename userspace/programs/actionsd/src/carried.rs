// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client's call can carry into an app.
//!
//! A client that read one app can send what it read out through another,
//! as text, as a number or as the choice of an ID. So every argument
//! carries data but one of which the client chose nothing but which of a
//! few: yes or no, a word of an enum the app declares, an ID that the app
//! itself handed this client, and a short list of these. An ID that a
//! client's call made, or whose item one changed, carries what was put
//! there, whichever client it was: the log knows those ([`Items`]). While
//! it is not known what a command of the client's changed, each ID may be
//! such a one ([`Changes`]).
//!
//! What follows from it, [`grants`](crate::grants) decides.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::hash::{BuildHasher, RandomState};

use consent::Note;
use dukui_actions_protocol::Arguments;
use manifest::bundle::actions::Action;
use serde_json::Value;

use crate::catalog::App;
use crate::grants::is_of;
use crate::log::{Items, Known};
use crate::now::Now;
use crate::places::{ID_MOST, Place, Places, id_text};
use crate::who::{AppKey, Identity};

#[cfg(test)]
mod tests;

/// What is known of what clients changed, for the judgment of one call.
#[derive(Clone, Copy, Debug)]
pub struct Changes<'a> {
    /// The items that clients changed.
    pub items: &'a Items,
    /// Whether a command may have changed any other item of the call's app
    /// too: one that the client could have called or have had called, and
    /// of which the app has not said what it touched.
    pub in_doubt: bool,
}

/// How many IDs one app handed one client are known. The oldest go, which
/// only makes a card more likely.
const HANDED_MOST: usize = 100_000;

/// How many are known in all, in memory of some 30 MB. When there are more,
/// all of the client and app that were not handed one for the longest go.
const HANDED_MOST_IN_ALL: usize = 1_000_000;

/// The longest list that carries nothing, of yes or no answers, of fixed
/// words or of IDs, as the manifest's reader has it: a longer one spells
/// out any text, by which it names and in what order.
const SMALL_LIST_MOST: u64 = 8;

/// How many changed items a card names: more than a person reads. The
/// card is shown for one as for a hundred.
const NOTES_MOST: usize = 8;

/// What the arguments of a call carry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carries {
    /// Whether they carry data from the client.
    pub data: bool,
    /// The items they name that clients changed, for the card.
    pub notes: Vec<Note>,
}

/// The IDs that apps handed clients.
#[derive(Debug, Default)]
pub struct Carried {
    handed: BTreeMap<(Identity, AppKey), Handed>,
    /// The key IDs are known by, drawn at each start.
    hasher: RandomState,
    /// How many IDs are known in all.
    count: usize,
    /// Counts up with each ID handed out.
    turn: u64,
}

/// The IDs one app handed one client, each as a hash of its type and text:
/// a client that knows neither the key nor the hashes finds no other ID
/// with the same one.
#[derive(Debug, Default)]
struct Handed {
    known: HashSet<u64>,
    /// The same, the oldest first.
    order: VecDeque<u64>,
    /// The turn of the last.
    last: u64,
}

impl Carried {
    /// `app` answered a call of `who`'s of `action` with `answer`, as the
    /// app gave it and not wrapped.
    pub fn answered(&mut self, who: &Identity, app: &App, action: &Action, answer: &Value) {
        Places::ids_in_answer(action, &app.actions.ids, answer, &mut |kind, id| {
            self.handed(who, &app.key, kind, id);
        });
    }

    /// `app` handed `who` the ID `id` of the type `kind` in some other way:
    /// as what an argument may be, or as an open document's.
    pub fn handed(&mut self, who: &Identity, app: &AppKey, kind: &str, id: &str) {
        if id.len() > ID_MOST {
            return;
        }
        let hash = self.hasher.hash_one((kind, id));
        self.turn += 1;
        let handed = self.handed.entry((who.clone(), app.clone())).or_default();
        handed.last = self.turn;
        if !handed.known.insert(hash) {
            return;
        }
        handed.order.push_back(hash);
        self.count += 1;
        if handed.order.len() > HANDED_MOST
            && let Some(oldest) = handed.order.pop_front()
        {
            handed.known.remove(&oldest);
            self.count -= 1;
        }
        if self.count > HANDED_MOST_IN_ALL {
            let oldest = self.handed.iter().min_by_key(|(_, handed)| handed.last);
            if let Some(oldest) = oldest.map(|(whose, _)| whose.clone()) {
                self.keep(|whose| *whose != oldest);
            }
        }
    }

    /// What a call of `action` of `app` with these `arguments` carries from
    /// `who`.
    pub fn of(
        &self,
        who: &Identity,
        app: &App,
        action: &Action,
        arguments: &Arguments,
        changes: Changes<'_>,
        now: Now,
    ) -> Carries {
        let mut judge = Judge {
            places: Places::of_arguments(action, &app.actions.ids),
            app: &app.key,
            handed: self.handed.get(&(who.clone(), app.key.clone())),
            hasher: &self.hasher,
            changes,
            now,
            notes: Vec::new(),
        };
        let mut data = false;
        for (name, value) in arguments {
            // Each is looked at, for its notes, also once the answer is
            // known.
            data |= match judge.places.argument(name) {
                Some(schema) => judge.carries(schema, value, false),
                None => true,
            };
        }
        Carries { data, notes: judge.notes }
    }

    /// The person took `app` back from `who`: what it handed out is of no
    /// more use.
    pub fn taken_back(&mut self, who: &Identity, app: &AppKey) {
        self.keep(|(client, of)| client != who || of != app);
    }

    /// The process `process` ended, and with it each client that is it.
    pub fn ended(&mut self, process: u64) {
        self.keep(|(client, _)| client.ends_with() != Some(process));
    }

    /// `app` was removed.
    pub fn removed(&mut self, app: &AppKey) {
        self.keep(|(client, of)| of != app && !is_of(client, app));
    }

    fn keep(&mut self, stays: impl Fn(&(Identity, AppKey)) -> bool) {
        self.handed.retain(|whose, _| stays(whose));
        self.count = self.handed.values().map(|handed| handed.order.len()).sum();
    }
}

/// Goes through the arguments of one call.
struct Judge<'a> {
    places: Places<'a>,
    app: &'a AppKey,
    handed: Option<&'a Handed>,
    hasher: &'a RandomState,
    changes: Changes<'a>,
    now: Now,
    notes: Vec<Note>,
}

impl<'a> Judge<'a> {
    /// Whether `value`, of `schema`, carries data. A `listed` one is in a
    /// list, where another list would spell out data by its length.
    fn carries(&mut self, schema: &'a Value, value: &Value, listed: bool) -> bool {
        let Some(places) = self.places.fitting(schema, value) else { return true };
        // What can be two things is as bad as the worse of them.
        places.iter().fold(places.is_empty(), |carries, place| {
            self.carries_at(*place, value, listed) || carries
        })
    }

    fn carries_at(&mut self, place: Place<'a>, value: &Value, listed: bool) -> bool {
        let schema = match place {
            Place::Id(kind) => return self.id_carries(kind, value),
            Place::Of(schema) => schema,
        };
        match value {
            Value::Null | Value::Bool(_) => false,
            Value::String(_) => schema.get("enum").is_none(),
            Value::Array(items) if !listed => self.list_carries(schema, items),
            _ => true,
        }
    }

    fn list_carries(&mut self, schema: &'a Value, items: &[Value]) -> bool {
        let Some(of) = schema.get("items") else { return true };
        let ids = self
            .places
            .choices(of)
            .is_some_and(|places| places.iter().all(|place| matches!(place, Place::Id(_))));
        // Nothing here checked the list against its schema.
        let long = items.len() as u64 > SMALL_LIST_MOST;
        let carries = if ids {
            // A list that names one item twice says more than which items.
            let mut met = HashSet::new();
            long || !items.iter().all(|item| met.insert(id_text(item)))
        } else {
            let most = schema.get("maxItems").and_then(Value::as_u64);
            long || most.is_none_or(|most| most > SMALL_LIST_MOST)
        };
        items.iter().fold(carries, |carries, item| self.carries(of, item, true) || carries)
    }

    fn id_carries(&mut self, kind: &str, value: &Value) -> bool {
        let Some(id) = id_text(value) else { return true };
        match self.changes.items.known(self.app, kind, &id, self.now) {
            Known::Untouched if !self.changes.in_doubt => {}
            Known::Untouched | Known::Unsure => return true,
            Known::Changed(item) => {
                let note = Note::Changed {
                    client: item.client.clone(),
                    item: item.name.clone(),
                    ago: self.now.wall.saturating_sub(item.at),
                };
                if self.notes.len() < NOTES_MOST && !self.notes.contains(&note) {
                    self.notes.push(note);
                }
                return true;
            }
        }
        let hash = self.hasher.hash_one((kind, id.as_str()));
        self.handed.is_none_or(|handed| !handed.known.contains(&hash))
    }
}
