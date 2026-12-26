// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of the index in memory, while somebody asks for files.
//!
//! Every letter that a person types goes through all the names there are,
//! which takes a few milliseconds from memory and far too long from the
//! drive. They are loaded when a program connects, kept up with each
//! change, and dropped when nobody has asked for a while.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use file_work::split;
use finding::class::Class;
use finding::names::Names;
use finding::order::{Opened, Rank, Typed, Why};
use finding::question::Question;

use crate::store::{Id, Result, Store, Thing};

/// How many nanoseconds a second has.
const SECOND: i64 = 1_000_000_000;

/// All names, with what a question asks about each.
#[derive(Debug, Default)]
pub struct Shelf {
    names: Names,
    /// One for each of the names, by their numbers.
    entries: Vec<Entry>,
    by_id: HashMap<Id, u32>,
    opened: HashMap<Id, Opened>,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    id: Id,
    folder: Id,
    size: u64,
    /// In seconds from 1970.
    changed: i64,
    class: Class,
    /// Whether another entry is what this one was, or nothing is.
    gone: bool,
    hidden: bool,
}

/// What a question asks for, as the shelf is looked through for it.
#[derive(Debug)]
pub struct Sought<'a> {
    /// The question.
    pub question: &'a Question,
    /// The folders to look in, with all that is in them; none for all.
    pub folders: Option<&'a [Id]>,
    /// Those folders in which something is more than something below them.
    pub here: &'a [Id],
    /// Whether what is hidden is looked at, too.
    pub hidden: bool,
    /// The time, in seconds from 1970.
    pub now: i64,
}

/// The files that were found: the numbers of the first, in their order, and
/// how many there are.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The first, as many as were asked for.
    pub first: Vec<(Id, Why, u32)>,
    /// Of how many.
    pub count: u64,
}

/// Files, by their numbers in the store: a bit for each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bits(Vec<u64>);

impl Bits {
    /// None.
    pub const EMPTY: Bits = Bits(Vec::new());

    /// Adds `id`.
    pub fn add(&mut self, id: Id) {
        let at = id as usize / 64;
        if self.0.len() <= at {
            self.0.resize(at + 1, 0);
        }
        self.0[at] |= 1 << (id % 64);
    }

    /// Whether `id` is among them.
    #[must_use]
    pub fn has(&self, id: Id) -> bool {
        self.0.get(id as usize / 64).is_some_and(|bits| bits >> (id % 64) & 1 == 1)
    }
}

/// Which files have the words of a question inside: for each word that has
/// to be there, and for all together that must not be.
#[derive(Debug, Default)]
pub struct Insides<'a> {
    /// By the words' places in the question.
    pub wanted: Vec<&'a Bits>,
    /// Those with any word that must not be there.
    pub unwanted: Vec<&'a Bits>,
}

impl Shelf {
    /// All that `store` has, and what was opened by its path.
    ///
    /// # Errors
    ///
    /// What reading it fails with.
    pub fn load(store: &Store, opened: &[(String, Opened)]) -> Result<Shelf> {
        // Room for all at once, and for some that come later: growing would
        // take twice the memory for a moment.
        let names = usize::try_from(store.counts().names).unwrap_or(0);
        let room = names + names / 16;
        let mut shelf = Shelf {
            entries: Vec::with_capacity(room),
            by_id: HashMap::with_capacity(room),
            ..Shelf::default()
        };
        store.each(|thing| shelf.put(thing))?;
        for (path, opened) in opened {
            if let Some(thing) = store.at(path)? {
                shelf.opened.insert(thing.id, *opened);
            }
        }
        Ok(shelf)
    }

    /// Takes `thing` as it is now, new or not.
    pub fn put(&mut self, thing: &Thing) {
        let name = if thing.folder == 0 {
            split(&thing.name).map_or(thing.name.as_str(), |(_, name)| name)
        } else {
            thing.name.as_str()
        };
        self.remove(thing.id);
        let number = self.entries.len();
        // With more names than there is room for, the rest is not found.
        if self.names.add(name).is_none() {
            return;
        }
        self.by_id.insert(thing.id, number as u32);
        self.entries.push(Entry {
            id: thing.id,
            folder: thing.folder,
            size: thing.seen.size,
            changed: thing.seen.changed.div_euclid(SECOND),
            class: thing.seen.class,
            gone: false,
            hidden: name.starts_with('.'),
        });
    }

    /// Takes the thing `id` away.
    pub fn remove(&mut self, id: Id) {
        if let Some(number) = self.by_id.remove(&id) {
            self.entries[number as usize].gone = true;
        }
    }

    /// Whether so many of the names are of things that are gone or have
    /// another name now that loading them again is better.
    #[must_use]
    pub fn is_worn(&self) -> bool {
        self.entries.len() > 2 * self.by_id.len() + 1_000
    }

    /// The files that fit, the `most` first of them, by their names; with
    /// `insides`, those that fit only by what is inside them, or by some
    /// words in the name and the others inside. A word that must not be
    /// there may be in neither.
    #[must_use]
    pub fn find(&self, sought: &Sought<'_>, most: usize, insides: &Insides<'_>) -> [Found; 2] {
        let typed = Typed::new(sought.question);
        let held = typed.held(&self.names);
        let mut by_name = Vec::new();
        let mut by_inside = Vec::new();
        for (number, entry) in self.fitting(sought, &typed, insides) {
            if let Some(why) = typed.why(&self.names, &held, number) {
                by_name.push(self.ranked(sought, entry, number, why));
                continue;
            }
            let missing = held.missing(number);
            let is_inside =
                |(at, files): (usize, &&Bits)| missing >> at & 1 == 0 || files.has(entry.id);
            if !insides.wanted.is_empty() && insides.wanted.iter().enumerate().all(is_inside) {
                by_inside.push(self.ranked(sought, entry, number, Why::Inside));
            }
        }
        [self.first(by_name, most), self.first(by_inside, most)]
    }

    /// The files whose names nearly fit.
    #[must_use]
    pub fn near(&self, sought: &Sought<'_>, most: usize) -> Found {
        let typed = Typed::new(sought.question);
        let near: HashSet<usize> = typed.near(&self.names).into_iter().collect();
        if near.is_empty() {
            return Found::default();
        }
        let no_insides = Insides::default();
        let fitting = self.fitting(sought, &typed, &no_insides);
        let near = fitting.filter(|(number, _)| near.contains(number));
        let near = near.map(|(number, entry)| self.ranked(sought, entry, number, Why::Near));
        self.first(near.collect(), most)
    }

    /// The hidden folders in those that are looked in.
    #[must_use]
    pub fn hidden_folders(&self, sought: &Sought<'_>) -> Vec<Id> {
        let mut scope = sought.folders.map(|folders| Scope::new(self, folders));
        let hidden = self.entries.iter().filter(|entry| {
            !entry.gone
                && entry.hidden
                && entry.class == Class::Folder
                && scope.as_mut().is_none_or(|scope| scope.has(self, entry))
        });
        hidden.map(|entry| entry.id).collect()
    }

    /// The entries, with their numbers, that fit the question in all but
    /// the words that have to be there.
    fn fitting(
        &self,
        sought: &Sought<'_>,
        typed: &Typed,
        insides: &Insides<'_>,
    ) -> impl Iterator<Item = (usize, &Entry)> {
        let mut scope = sought.folders.map(|folders| Scope::new(self, folders));
        let left_out = typed.left_out(&self.names);
        let fits = sought.question.fits(sought.now);
        let finds_hidden = sought.hidden || sought.question.finds_hidden();
        self.entries.iter().enumerate().filter(move |(number, entry)| {
            !entry.gone
                && (finds_hidden || !entry.hidden)
                && scope.as_mut().is_none_or(|scope| scope.has(self, entry))
                && !left_out.as_ref().is_some_and(|out| out[*number])
                && !insides.unwanted.iter().any(|files| files.has(entry.id))
                && fits.holds((entry.class, entry.size, entry.changed), || self.names.name(*number))
        })
    }

    fn ranked(&self, sought: &Sought<'_>, entry: &Entry, number: usize, why: Why) -> Ranked {
        let here = sought.here.contains(&entry.folder);
        let opened = self.opened.get(&entry.id).map_or(0, |opened| opened.worth(sought.now));
        Ranked {
            rank: Rank::new(here, why, opened, entry.changed).for_size(sought.question, entry.size),
            number: number as u32,
            why,
            opened,
        }
    }

    /// The `most` first of `found`, in their order.
    fn first(&self, mut found: Vec<Ranked>, most: usize) -> Found {
        let order = |a: &Ranked, b: &Ranked| -> Ordering {
            let name = |one: &Ranked| self.names.name(one.number as usize);
            a.rank.cmp(&b.rank).then_with(|| name(a).cmp(name(b))).then(a.number.cmp(&b.number))
        };
        let count = found.len() as u64;
        if found.len() > most {
            found.select_nth_unstable_by(most, order);
            found.truncate(most);
        }
        found.sort_unstable_by(order);
        let row = |one: &Ranked| (self.entries[one.number as usize].id, one.why, one.opened);
        Found { first: found.iter().map(row).collect(), count }
    }
}

/// An entry that was found, as it is ordered.
struct Ranked {
    rank: Rank,
    number: u32,
    why: Why,
    opened: u32,
}

/// Which folders are in those that are looked in.
struct Scope {
    /// Of each entry that is a folder, once it was asked for, whether what
    /// is in it is looked at.
    known: Vec<Option<bool>>,
    folders: HashSet<Id>,
}

impl Scope {
    fn new(shelf: &Shelf, folders: &[Id]) -> Scope {
        Scope { known: vec![None; shelf.entries.len()], folders: folders.iter().copied().collect() }
    }

    /// Whether `entry` is in one of the folders, however deep.
    fn has(&mut self, shelf: &Shelf, entry: &Entry) -> bool {
        let mut way = Vec::new();
        let mut folder = entry.folder;
        let has = loop {
            if self.folders.contains(&folder) {
                break true;
            }
            let Some(&number) = shelf.by_id.get(&folder) else { break false };
            if let Some(known) = self.known[number as usize] {
                break known;
            }
            way.push(number);
            folder = shelf.entries[number as usize].folder;
        };
        for number in way {
            self.known[number as usize] = Some(has);
        }
        has
    }
}
