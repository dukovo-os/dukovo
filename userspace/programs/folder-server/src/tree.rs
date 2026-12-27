// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders above the places, and which places there are.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::nodes::{LetGo, Node, Nodes};
use crate::place::Place;
use crate::{Files, Who, is_name};

/// A place of a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlaceId(pub(crate) u64);

/// A folder above the places. The tree's root is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FolderId(pub(crate) u64);

pub(crate) const TOP: FolderId = FolderId(0);

/// What a name in a folder of the tree leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Child {
    Folder(FolderId),
    Place(PlaceId),
}

/// The places, and the folders they are in. A clone is the same tree.
#[derive(Clone)]
pub struct Tree {
    pub(crate) owner: Who,
    pub(crate) made: SystemTime,
    /// What takes in what no program hears of.
    pub(crate) report: fn(&str),
    inner: Arc<Mutex<Inner>>,
}

pub(crate) struct Inner {
    folders: HashMap<FolderId, BTreeMap<String, Child>>,
    places: HashMap<PlaceId, Arc<Place>>,
    /// The place at the root, if the tree is that place alone. Its numbers
    /// are then the kernel's.
    pub(crate) alone: Option<PlaceId>,
    pub(crate) nodes: Nodes,
    pub(crate) let_go: LetGo,
    /// The last number of a folder or a place.
    last: u64,
    /// When the kernel last asked something.
    pub(crate) asked: Instant,
    /// How many requests have no answer yet.
    pub(crate) running: usize,
}

impl Tree {
    /// One with nothing in it, whose folders are `owner`'s alone. The
    /// kernel holds its nodes by numbers from `first` on.
    #[must_use]
    pub fn new(owner: Who, first: u64) -> Tree {
        let folders = HashMap::from([(TOP, BTreeMap::new())]);
        let inner = Inner {
            folders,
            places: HashMap::new(),
            alone: None,
            nodes: Nodes::new(first),
            let_go: LetGo::default(),
            last: TOP.0,
            asked: Instant::now(),
            running: 0,
        };
        let report = |why: &str| eprintln!("{why}");
        Tree { owner, made: SystemTime::now(), report, inner: Arc::new(Mutex::new(inner)) }
    }

    /// Has `report` take in what goes wrong once no program hears of it. It
    /// goes to standard error otherwise.
    #[must_use]
    pub fn reports(self, report: fn(&str)) -> Tree {
        Tree { report, ..self }
    }

    /// One that is the place of `files` itself, as a mount of one share is.
    #[must_use]
    pub fn alone(files: Box<dyn Files>) -> Tree {
        // Nothing in it is made here, so no folder has this owner.
        let tree = Tree::new(Who { uid: 0, gid: 0 }, crate::ROOT + 1);
        let id = tree.start(files);
        tree.lock().alone = Some(id);
        tree
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(&self, files: Box<dyn Files>) -> PlaceId {
        let mut inner = self.lock();
        let id = PlaceId(inner.next());
        inner.places.insert(id, Place::start(files));
        id
    }

    /// Puts the place of `files` at `path`, the names from the root on,
    /// with the folders on the way. None when a place is there or on the
    /// way, folders are at the path itself, or a name in it can be none;
    /// `files` then ends.
    pub fn put(&self, path: &[&str], mut files: Box<dyn Files>) -> Option<PlaceId> {
        let is_path = path.iter().all(|name| is_name(OsStr::new(name)));
        let Some((&name, above)) = path.split_last().filter(|_| is_path) else {
            files.end();
            return None;
        };
        let id = self.start(files);
        let mut inner = self.lock();
        let folder = inner.make_folders(above).filter(|folder| {
            inner.folders.get(folder).is_some_and(|names| !names.contains_key(name))
        });
        let Some(folder) = folder else {
            inner.end(id);
            return None;
        };
        inner.names(folder).insert(name.to_owned(), Child::Place(id));
        Some(id)
    }

    /// Takes a place out of the tree, and the folders above it that have
    /// nothing else. What programs have open there fails from here on.
    pub fn take_away(&self, id: PlaceId) {
        let mut inner = self.lock();
        inner.end(id);
        let is_it = |child: &Child| *child == Child::Place(id);
        for names in inner.folders.values_mut() {
            names.retain(|_, child| !is_it(child));
        }
        inner.remove_empty_folders();
    }

    /// How long the kernel has asked nothing while it held no node: zero
    /// while it holds one or waits for an answer.
    #[must_use]
    pub fn idle(&self) -> Duration {
        let inner = self.lock();
        if inner.running > 0 || !inner.nodes.is_empty(&inner.let_go) {
            return Duration::ZERO;
        }
        inner.asked.elapsed()
    }

    /// Ends every place, and waits until each has closed what is open and
    /// left, for `within` at the most.
    pub fn end(&self, within: Duration) {
        let places: Vec<Arc<Place>> = {
            let mut inner = self.lock();
            inner.folders.retain(|&id, _| id == TOP);
            inner.names(TOP).clear();
            inner.places.drain().map(|(_, place)| place).collect()
        };
        places.iter().for_each(|place| place.end());
        let until = Instant::now() + within;
        for place in places {
            place.wait_ended(until);
        }
    }
}

impl Inner {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn names(&mut self, folder: FolderId) -> &mut BTreeMap<String, Child> {
        self.folders.entry(folder).or_default()
    }

    /// The folder at `path`, made where it is not there. None if a place is
    /// on the way.
    fn make_folders(&mut self, path: &[&str]) -> Option<FolderId> {
        let mut at = TOP;
        for &name in path {
            at = match self.child(at, name) {
                Some(Child::Folder(folder)) => folder,
                Some(Child::Place(_)) => return None,
                None => {
                    let made = FolderId(self.next());
                    self.names(at).insert(name.to_owned(), Child::Folder(made));
                    self.folders.insert(made, BTreeMap::new());
                    made
                }
            };
        }
        Some(at)
    }

    /// Removes the folders with nothing in them, those above them that this
    /// empties too, but for the root.
    fn remove_empty_folders(&mut self) {
        loop {
            let empty = self.folders.iter().find(|(id, names)| **id != TOP && names.is_empty());
            let Some((&empty, _)) = empty else { return };
            self.folders.remove(&empty);
            for names in self.folders.values_mut() {
                names.retain(|_, child| *child != Child::Folder(empty));
            }
        }
    }

    fn end(&mut self, id: PlaceId) {
        if let Some(place) = self.places.remove(&id) {
            place.end();
        }
    }

    /// What `name` leads to in `folder`.
    pub(crate) fn child(&self, folder: FolderId, name: &str) -> Option<Child> {
        self.folders.get(&folder)?.get(name).copied()
    }

    /// The names in `folder`, in order. None once it is gone.
    pub(crate) fn children(&self, folder: FolderId) -> Option<impl Iterator<Item = &str>> {
        Some(self.folders.get(&folder)?.keys().map(String::as_str))
    }

    pub(crate) fn place(&self, id: PlaceId) -> Option<Arc<Place>> {
        self.places.get(&id).cloned()
    }

    /// What the kernel's `number` stands for.
    pub(crate) fn node(&self, number: u64) -> Option<Node> {
        match self.alone {
            Some(place) => Some(Node::In(place, number)),
            None if number == crate::ROOT => Some(Node::Folder(TOP)),
            None => self.nodes.get(number),
        }
    }

    /// The number of a place's `node` for the kernel, given once more.
    pub(crate) fn give(&mut self, place: PlaceId, node: u64) -> u64 {
        if self.alone.is_some() { node } else { self.nodes.give(Node::In(place, node)) }
    }
}
