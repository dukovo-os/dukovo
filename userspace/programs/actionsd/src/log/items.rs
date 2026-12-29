// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients did to the items of the person's apps in the last 30 days:
//! which they made or changed, and which they gave another name. A card
//! that names such an item says so, and an ID of one carries data.
//!
//! It is the log's in short, kept in memory. A client that changes more
//! items than there is room for hides nothing by it: from then on every
//! item of that app this does not know counts as changed, and what the
//! name of one was is looked up in the log.
//!
//! An app that stopped, or did not answer, never said what the command it
//! ran had touched. Which items that were is not known, so it is kept
//! beside them, by who answers for the client that called it. It says
//! something about the calls of that one's clients alone
//! ([`Items::is_in_doubt`]): a client whose commands end like that could
//! otherwise have every other client's calls ask the person.

use std::collections::BTreeMap;

use dukui_actions_protocol::Touched;

use super::clock::Clock;
use super::{By, KEPT_SECONDS, Record, Said, What, cut};
use crate::now::Now;
use crate::places::ID_MOST;
use crate::who::{AppKey, Owner};

/// How many items of one app are known: more than a person's clients
/// change in a month of work, in memory of some 10 MB.
const ITEMS_MOST: usize = 50_000;

/// The longest name of a type of ID, in characters, that the reader of a
/// manifest takes.
const KIND_MOST: usize = 200;

/// The items clients changed, by their apps. An app comes in with an item
/// that a client the person allowed to use it changed.
#[derive(Debug, Default)]
pub struct Items {
    apps: BTreeMap<AppKey, OfApp>,
    /// Whether a file of the log could not be read, and what it says of
    /// any item is not known.
    unread: bool,
    /// By which clock what clients did is too old to count.
    pub(super) clock: Clock,
}

#[derive(Debug, Default)]
struct OfApp {
    /// By the type of the ID and the ID.
    items: BTreeMap<(String, String), Item>,
    /// When an item was last left out for want of room.
    left_out: Option<u64>,
    /// The commands that ended with no word on what they touched, by who
    /// answers for their clients. An owner is one of the apps the person
    /// granted this one to, the terminal or whoever is remote.
    untold: BTreeMap<Owner, Untold>,
}

/// Commands that ended with no word on what they touched.
#[derive(Debug, Default)]
struct Untold {
    /// How many.
    count: usize,
    /// When the last of them ended, in seconds since 1970.
    last: u64,
}

/// An item a client made or changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Whose client did so last.
    pub client: String,
    /// When, in seconds since 1970.
    pub at: u64,
    /// The name it had then.
    pub name: String,
    /// The name a client gave it.
    pub renamed: Option<Renamed>,
}

/// A name a client gave an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    /// Whose client.
    pub client: String,
    /// When, in seconds since 1970.
    pub at: u64,
    /// The name.
    pub to: String,
    /// The name it had before clients gave it others.
    pub was: String,
}

/// What is known of what clients did to an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known<'a> {
    /// No client made or changed it.
    Untouched,
    /// One did.
    Changed(&'a Item),
    /// One may have.
    Unsure,
}

impl Items {
    /// Takes in what `record` says was changed.
    pub fn take(&mut self, record: &Record) {
        let (By::Client { name, owner, .. }, Some(app), What::Call { targets, said, .. }) =
            (&record.by, &record.app, &record.what)
        else {
            return;
        };
        for touched in targets.iter().filter(|touched| changed(touched)) {
            self.take_one(&app.key, name, touched, record.at);
        }
        match said {
            Said::AtEnd => {}
            Said::Nothing => {
                let of_app = self.apps.entry(app.key.clone()).or_default();
                let untold = of_app.untold.entry(owner.clone()).or_default();
                *untold = Untold { count: untold.count + 1, last: record.at };
            }
            Said::Later => {
                let of_app = self.apps.get_mut(&app.key);
                if let Some(untold) = of_app.and_then(|app| app.untold.get_mut(owner)) {
                    untold.count = untold.count.saturating_sub(1);
                }
            }
        }
    }

    fn take_one(&mut self, app: &AppKey, client: &str, touched: &Touched, at: u64) {
        let of_app = self.apps.entry(app.clone()).or_default();
        let known = (touched.kind.clone(), touched.id.clone());
        let fits = touched.kind.chars().count() <= KIND_MOST && touched.id.len() <= ID_MOST;
        let room = of_app.items.len() < ITEMS_MOST || of_app.items.contains_key(&known);
        if !fits || !room {
            of_app.left_out = Some(at);
            return;
        }
        let before = of_app.items.remove(&known);
        let item = Item {
            client: client.to_owned(),
            at,
            name: cut(touched.after.as_ref().or(touched.before.as_ref()).map_or("", |name| name)),
            renamed: renamed(before, client, touched, at),
        };
        of_app.items.insert(known, item);
    }

    /// What clients did to the item `id` of the type `kind` of `app`.
    pub fn known(&self, app: &AppKey, kind: &str, id: &str, now: Now) -> Known<'_> {
        let of_app = self.apps.get(app);
        let item = of_app.and_then(|app| app.items.get(&(kind.to_owned(), id.to_owned())));
        match item {
            Some(item) if self.holds(item.at, now) => Known::Changed(item),
            _ if self.unread || self.left_out(of_app, now) => Known::Unsure,
            _ => Known::Untouched,
        }
    }

    fn left_out(&self, of_app: Option<&OfApp>, now: Now) -> bool {
        of_app.and_then(|app| app.left_out).is_some_and(|at| self.holds(at, now))
    }

    /// Whether a command that a client of `owner`'s called may have
    /// changed any item of `app`, which has not said what it touched. For
    /// how long that counts is for how long a change does.
    pub fn is_in_doubt(&self, app: &AppKey, owner: &Owner, now: Now) -> bool {
        let untold = self.apps.get(app).and_then(|app| app.untold.get(owner));
        untold.is_some_and(|untold| untold.count > 0 && self.holds(untold.last, now))
    }

    /// Whether the log goes back to `at` still.
    fn holds(&self, at: u64, now: Now) -> bool {
        self.clock.holds(at, KEPT_SECONDS, now)
    }

    /// Notes that a file of the log could not be read.
    pub(super) fn miss(&mut self) {
        self.unread = true;
    }

    /// Lets go of what is older than the log goes back.
    pub(super) fn forget(&mut self, now: Now) {
        let clock = self.clock;
        let holds = |at: u64| clock.holds(at, KEPT_SECONDS, now);
        for app in self.apps.values_mut() {
            app.items.retain(|_, item| holds(item.at));
            app.left_out = app.left_out.filter(|at| holds(*at));
            app.untold.retain(|_, untold| untold.count > 0 && holds(untold.last));
        }
        self.apps.retain(|_, app| {
            !app.items.is_empty() || app.left_out.is_some() || !app.untold.is_empty()
        });
    }
}

/// Whether the call changed an item, made it or removed it, whichever of
/// the ways to say so the app chose.
fn changed(touched: &Touched) -> bool {
    touched.changed || touched.before != touched.after
}

/// The name clients gave an item, after the last of them touched it.
/// `before` is what was known of it.
fn renamed(before: Option<Item>, client: &str, touched: &Touched, at: u64) -> Option<Renamed> {
    let earlier = before.and_then(|item| item.renamed);
    let (Some(was), Some(to)) = (&touched.before, &touched.after) else { return earlier };
    let (was, to) = (cut(was), cut(to));
    if was == to {
        return earlier;
    }
    // One renamed twice shows the name the person knew it by, and not the
    // one a client gave it in between.
    let was = earlier.filter(|earlier| earlier.to == was).map_or(was, |earlier| earlier.was);
    (was != to).then(|| Renamed { client: client.to_owned(), at, to, was })
}
