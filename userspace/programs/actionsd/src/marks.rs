// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The marks on what is in the person's apps: what a client, a web page or
//! another program changed there, as each app tells it. A mark stands for
//! as long as what it is on, so that work the app does later by itself,
//! such as sending a draft, is asked about as the work of whoever changed
//! the draft (section 42.3 of the DukUI design).
//!
//! An app says who left a mark by a name, which the person reads on the
//! card. What is decided about a client, such as an "always" or a refusal
//! that counts, goes by who the service itself knows made that call, and
//! by nobody where it knows of none.
//!
//! An app tells all of its marks again with its first message, and those
//! of one that does not run stay until then. They are kept across restarts
//! of the service, so that what the person refused stays refused, and the
//! log keeps the records they point to.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use consent::Wants;
use dukui_actions_protocol::{By as MarkBy, ITEM_MOST, Mark};
use serde::{Deserialize, Serialize};

use crate::call::fit;
use crate::log::{By, Record, What};
use crate::store::{Store, Version};
use crate::who::{AppKey, Identity, Named};

#[cfg(test)]
mod tests;

/// How many marks of one app are known. One takes a change that a client
/// or a page made, and goes with what it is on, so an app with more has
/// more of the person's things waiting than they could look at. Past that
/// the oldest go, and work that meets one of them is refused.
const MARKS_MOST: usize = 10_000;

/// How long before or after a mark, in seconds, the record of its call is:
/// a call runs for ten minutes at most, and what it set going may change
/// something a while after it was answered.
const NEAR: u64 = 3600;

/// The marks of every app.
#[derive(Debug, Default)]
pub struct Marks {
    apps: BTreeMap<AppKey, OfApp>,
    /// Whether they changed since they were written.
    unsaved: bool,
}

/// The marks of one app.
#[derive(Debug, Default)]
struct OfApp {
    marks: BTreeMap<u64, Kept>,
    /// The same marks by when they were left, the oldest first.
    by_time: BTreeSet<(u64, u64)>,
    /// What the person does not want to be asked about a mark again, by
    /// its number and what the app would do with the item.
    refused: BTreeSet<(u64, u8)>,
    /// The marks the person ended that the app has not said are gone, the
    /// last [`MARKS_MOST`]. No number comes again, so what it says of one
    /// until then crossed the word that it ended.
    ended: BTreeSet<u64>,
}

/// A mark that stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The mark, as the app told it.
    pub mark: Mark,
    /// Who left it, if the service made the call.
    pub left_by: Option<Named>,
}

/// The file they are kept in, in the store.
const FILE: &str = "marks.json";

/// How many marks of one app it holds, and how many of them all, the last
/// ones: with the longest texts they fit what the store reads, and no app
/// can crowd out the marks of others. An app tells the rest itself.
const STORED_OF_ONE: usize = 500;
const STORED_MOST: usize = 3_000;

/// What the file holds.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: Version<1>,
    apps: Vec<StoredApp>,
}

/// The marks of one app, in the file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredApp {
    app: AppKey,
    marks: Vec<StoredMark>,
    refused: BTreeSet<(u64, u8)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    ended: BTreeSet<u64>,
}

/// A mark in the file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredMark {
    mark: Mark,
    /// Only a client that is the same one after its process ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left_by: Option<Named>,
}

/// Finds which client left a mark, among those whose calls the app ran.
pub type Finds<'a> = &'a dyn Fn(&Mark) -> Option<Named>;

/// What a mark says of who left it, as a card names them.
pub fn name(mark: &Mark) -> &str {
    match &mark.by {
        MarkBy::Client { name } => name,
        MarkBy::Page { site } => site,
        MarkBy::Program { program } => program,
    }
}

impl Marks {
    /// What `store` has of them; and, for the log, why it was not read.
    pub fn open(store: &Store) -> (Marks, Option<String>) {
        let (stored, lost) = store.read::<Stored>(FILE);
        let mut marks = Marks::default();
        for StoredApp { app, marks: stored, refused, ended } in stored.apps {
            let of_app = marks.apps.entry(app).or_default();
            for StoredMark { mark, left_by } in stored {
                of_app.keep(mark, &|_| left_by.clone());
            }
            (of_app.refused, of_app.ended) = (refused, ended);
        }
        (marks, lost)
    }

    /// Whether there is something to [`save`](Marks::save).
    pub fn is_unsaved(&self) -> bool {
        self.unsaved
    }

    /// Writes them to `store`, if they changed.
    ///
    /// # Errors
    ///
    /// Why they were not written, as on a full disk.
    pub fn save(&mut self, store: &Store) -> io::Result<()> {
        if !self.unsaved {
            return Ok(());
        }
        let mut all = Vec::new();
        for (app, of_app) in &self.apps {
            let last = of_app.by_time.iter().rev().take(STORED_OF_ONE);
            all.extend(last.map(|(at, number)| (*at, *number, app)));
        }
        all.sort_unstable_by(|one, other| other.cmp(one));
        all.truncate(STORED_MOST);
        let mut apps: BTreeMap<&AppKey, StoredApp> = BTreeMap::new();
        let empty = |app: &AppKey| StoredApp {
            app: app.clone(),
            marks: Vec::new(),
            refused: BTreeSet::new(),
            ended: BTreeSet::new(),
        };
        for (_, number, app) in all {
            let Some(of_app) = self.apps.get(app) else { continue };
            let Some(Kept { mark, left_by }) = of_app.marks.get(&number) else { continue };
            let stored = apps.entry(app).or_insert_with(|| empty(app));
            let left_by = left_by.clone().filter(|who| who.identity.lasts());
            stored.marks.push(StoredMark { mark: mark.clone(), left_by });
            let refused = of_app.refused.range((number, 0)..=(number, u8::MAX));
            stored.refused.extend(refused.copied());
        }
        let ended = self.apps.iter().flat_map(|(app, of_app)| {
            of_app.ended.iter().rev().take(STORED_OF_ONE).map(move |number| (app, *number))
        });
        for (app, number) in ended.take(STORED_MOST) {
            apps.entry(app).or_insert_with(|| empty(app)).ended.insert(number);
        }
        let apps = apps.into_values().collect();
        store.write(FILE, &Stored { version: Version, apps })?;
        self.unsaved = false;
        Ok(())
    }

    /// `app` begins to tell of its marks, with all it has.
    pub fn told(&mut self, app: &AppKey, marks: Vec<Mark>, finds: Finds<'_>) {
        let before = self.apps.remove(app).unwrap_or_default();
        let of_app = self.apps.entry(app.clone()).or_default();
        for mark in marks {
            let number = mark.number;
            if before.ended.contains(&number) {
                of_app.ended.insert(number);
                continue;
            }
            of_app.keep(mark, finds);
            // One known from before the app started again is still of the
            // client that left it, whose call the new connection knows
            // nothing of.
            if let (Some(kept), Some(known)) =
                (of_app.marks.get_mut(&number), before.marks.get(&number))
                && kept.mark == known.mark
            {
                kept.left_by.clone_from(&known.left_by);
            }
        }
        of_app.refused = before.refused;
        of_app.refused.retain(|(number, _)| of_app.marks.contains_key(number));
        // An app that starts with the marks it had is no reason to write.
        self.unsaved |= !of_app.marks.values().eq(before.marks.values());
        self.unsaved |= of_app.ended != before.ended;
        self.tidy(app);
    }

    /// `app` tells of the marks that were `left` and of those that `ended`.
    pub fn changed(&mut self, app: &AppKey, left: Vec<Mark>, ended: &[u64], finds: Finds<'_>) {
        let of_app = self.apps.entry(app.clone()).or_default();
        for number in ended {
            of_app.drop(*number);
            of_app.ended.remove(number);
        }
        for mark in left {
            if !of_app.ended.contains(&mark.number) {
                of_app.keep(mark, finds);
            }
        }
        self.unsaved = true;
        self.tidy(app);
    }

    /// The person took `app`, or everything, back from `who`: the marks that
    /// client left there end. Returns the apps that had one.
    pub fn take_back(&mut self, who: &Identity, app: Option<&AppKey>) -> Vec<AppKey> {
        let mut had = Vec::new();
        for (key, of_app) in &mut self.apps {
            let left = |kept: &&Kept| kept.left_by.as_ref().is_some_and(|by| by.identity == *who);
            if app.is_some_and(|app| app != key) || !of_app.marks.values().any(|kept| left(&kept)) {
                continue;
            }
            let ends = of_app.marks.values().filter(left).map(|kept| kept.mark.number);
            for number in ends.collect::<Vec<_>>() {
                of_app.drop(number);
                of_app.ended.insert(number);
                if of_app.ended.len() > MARKS_MOST {
                    of_app.ended.pop_first();
                }
            }
            had.push(key.clone());
        }
        self.unsaved |= !had.is_empty();
        had
    }

    /// The marks the person ended that `app` has not said are gone.
    pub fn ended(&self, app: &AppKey) -> Vec<u64> {
        self.apps.get(app).map_or_default(|of_app| of_app.ended.iter().copied().collect())
    }

    /// The marks with these `numbers`, each once. Nothing if the app names
    /// none, or one it did not tell of: a card could not say what is on it.
    pub fn met(&self, app: &AppKey, numbers: &[u64]) -> Option<Vec<&Kept>> {
        let of_app = self.apps.get(app)?;
        let numbers: BTreeSet<&u64> = numbers.iter().collect();
        let met: Option<Vec<&Kept>> =
            numbers.into_iter().map(|number| of_app.marks.get(number)).collect();
        met.filter(|met| !met.is_empty())
    }

    /// The person does not want to be asked again whether `app` may do what
    /// it `wants` with what these marks are on. That holds for as long as
    /// the marks stand.
    pub fn refuse(&mut self, app: &AppKey, wants: Wants, numbers: &[u64]) {
        if let Some(of_app) = self.apps.get_mut(app) {
            let standing = numbers.iter().filter(|number| of_app.marks.contains_key(number));
            of_app.refused.extend(standing.map(|number| (*number, wants as u8)));
            self.unsaved = true;
        }
    }

    /// Whether the person does not want to be asked that of one of these
    /// marks.
    pub fn is_refused(&self, app: &AppKey, wants: Wants, numbers: &[u64]) -> bool {
        let of_app = self.apps.get(app);
        of_app.is_some_and(|of_app| {
            numbers.iter().any(|number| of_app.refused.contains(&(*number, wants as u8)))
        })
    }

    /// The mark that says who may be behind what `app` asks of consoled(8):
    /// the last one a command left that `elevates`, by its ID, or else the
    /// last one.
    pub fn who_left(&self, app: &AppKey, elevates: &dyn Fn(&str) -> bool) -> Option<&Kept> {
        let of_app = self.apps.get(app)?;
        let last_first =
            || of_app.by_time.iter().rev().filter_map(|(_, number)| of_app.marks.get(number));
        last_first().find(|kept| elevates(&kept.mark.action)).or_else(|| last_first().next())
    }

    /// Whether a mark that stands may be of the call that `record` tells
    /// of.
    pub fn point_to(&self, record: &Record) -> bool {
        let (By::Client { name: client, .. }, Some(app), What::Call { action, .. }) =
            (&record.by, &record.app, &record.what)
        else {
            return false;
        };
        let Some(of_app) = self.apps.get(&app.key) else { return false };
        let near = (record.at.saturating_sub(NEAR), 0)..=(record.at.saturating_add(NEAR), u64::MAX);
        of_app.by_time.range(near).any(|(_, number)| {
            of_app.marks.get(number).is_some_and(|kept| {
                kept.mark.action == *action
                    && matches!(&kept.mark.by, MarkBy::Client { name } if name == client)
            })
        })
    }

    /// Lets go of the marks in the apps that are not `there` any more.
    pub fn keep(&mut self, there: impl Fn(&AppKey) -> bool) {
        let before = self.apps.len();
        self.apps.retain(|app, _| there(app));
        self.unsaved |= self.apps.len() != before;
    }

    fn tidy(&mut self, app: &AppKey) {
        let is_empty = |of_app: &OfApp| of_app.marks.is_empty() && of_app.ended.is_empty();
        if self.apps.get(app).is_some_and(is_empty) {
            self.apps.remove(app);
        }
    }
}

impl OfApp {
    fn keep(&mut self, mut mark: Mark, finds: Finds<'_>) {
        shorten(&mut mark);
        // An app may tell a mark that stands again, which changes nothing.
        if self.marks.get(&mark.number).is_some_and(|kept| kept.mark == mark) {
            return;
        }
        // Its number is of this mark alone, but what an app says of one may
        // change, and with it what the person refused.
        self.drop(mark.number);
        self.by_time.insert((mark.at, mark.number));
        let left_by = finds(&mark);
        self.marks.insert(mark.number, Kept { mark, left_by });
        if self.marks.len() > MARKS_MOST
            && let Some((_, oldest)) = self.by_time.first().copied()
        {
            self.drop(oldest);
        }
    }

    fn drop(&mut self, number: u64) {
        if let Some(kept) = self.marks.remove(&number) {
            self.by_time.remove(&(kept.mark.at, number));
            self.refused.retain(|(refused, _)| *refused != number);
        }
    }
}

/// Cuts each text of `mark` to what a card has room for.
fn shorten(mark: &mut Mark) {
    let name = match &mut mark.by {
        MarkBy::Client { name } => name,
        MarkBy::Page { site } => site,
        MarkBy::Program { program } => program,
    };
    *name = fit(name, consent::NAME_MOST);
    mark.action = fit(&mark.action, consent::NAME_MOST);
    mark.item = fit(&mark.item, ITEM_MOST);
}
