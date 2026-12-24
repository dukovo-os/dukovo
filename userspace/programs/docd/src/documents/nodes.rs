// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The nodes the kernel knows of an app's `/documents`: each a number that
//! stands for a name in a folder, for as long as the kernel uses it.
//!
//! A node keeps no file and no folder open, only where it is. A folder's
//! node stays while one of what is in it does, though the kernel has given it
//! back, since the way to a file leads through it.

use std::collections::{BTreeMap, HashMap};

use file_job::files::Kind;

/// The node of `/documents` itself, by FUSE's own rule.
pub const ROOT: u64 = 1;

/// What a node stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Is {
    /// `/documents`.
    Root,
    /// `/documents/N`.
    Number(u64),
    /// The file or folder that was handed over, or something in it: its name
    /// is its name on the disk.
    Real,
    /// A file that the app makes beside the one it was handed, by its number
    /// in docd's own folder.
    Made(u64),
    /// Nothing any more: it was removed or replaced, and only who has it open
    /// still has it.
    Gone,
}

/// A node.
#[derive(Debug)]
struct Node {
    /// The folder it is in, and what it is called there.
    at: (u64, String),
    is: Is,
    kind: Kind,
    /// How often the kernel was told of it and has not given it back.
    known: u64,
    /// How many nodes are in it.
    within: u64,
    /// The numbers of the names in it, for a listing that goes on.
    listing: Listing,
}

/// The numbers that a folder's names have in a listing. A program lists a
/// folder a part at a time, and removes what it read before it reads on: a
/// name keeps its number, so that none is passed over.
#[derive(Debug, Default)]
struct Listing {
    numbers: HashMap<String, u64>,
    last: u64,
}

/// The nodes.
#[derive(Debug)]
pub struct Nodes {
    all: HashMap<u64, Node>,
    /// Those that have a name, by it.
    by_name: HashMap<(u64, String), u64>,
    last: u64,
}

impl Nodes {
    /// None but the root. New ones are numbered after `after`: a docd that
    /// takes over from an earlier one gives no number that the kernel has
    /// from that one.
    #[must_use]
    pub fn new(after: u64) -> Nodes {
        let root = Node {
            at: (0, String::new()),
            is: Is::Root,
            kind: Kind::Folder,
            known: 1,
            within: 0,
            listing: Listing::default(),
        };
        Nodes { all: HashMap::from([(ROOT, root)]), by_name: HashMap::new(), last: after.max(ROOT) }
    }

    /// What the node `ino` stands for; none for a number nobody was given.
    #[must_use]
    pub fn is(&self, ino: u64) -> Option<&Is> {
        self.all.get(&ino).map(|node| &node.is)
    }

    /// The folder a node is in, and what it is called there.
    #[must_use]
    pub fn at(&self, ino: u64) -> Option<(u64, &str)> {
        self.all.get(&ino).map(|node| (node.at.0, node.at.1.as_str()))
    }

    /// The node of `name` in the node `parent`, which the kernel is told of
    /// once more: a new one if there is none that stands for `is`, or if that
    /// was not of this `kind`.
    pub fn find(&mut self, parent: u64, name: &str, is: Is, kind: Kind) -> u64 {
        let at = (parent, name.to_owned());
        if let Some(ino) = self.by_name.get(&at)
            && let Some(node) = self.all.get_mut(ino)
            && (&node.is, node.kind) == (&is, kind)
        {
            node.known += 1;
            return *ino;
        }
        self.leave(parent, name);
        self.last += 1;
        let ino = self.last;
        let listing = Listing::default();
        let node = Node { at: at.clone(), is, kind, known: 1, within: 0, listing };
        self.all.insert(ino, node);
        self.by_name.insert(at, ino);
        if let Some(parent) = self.all.get_mut(&parent) {
            parent.within += 1;
        }
        ino
    }

    /// Takes that the kernel gave a node back `times` times.
    pub fn forget(&mut self, ino: u64, times: u64) {
        if let Some(node) = self.all.get_mut(&ino) {
            node.known = node.known.saturating_sub(times);
        }
        let mut ino = ino;
        while ino != ROOT
            && let Some(node) = self.all.get(&ino)
            && (node.known, node.within) == (0, 0)
        {
            let Some(node) = self.all.remove(&ino) else { break };
            if self.by_name.get(&node.at) == Some(&ino) {
                self.by_name.remove(&node.at);
            }
            ino = node.at.0;
            if let Some(parent) = self.all.get_mut(&ino) {
                parent.within -= 1;
            }
        }
    }

    /// Takes that `name` in `parent` stands for nothing any more.
    pub fn leave(&mut self, parent: u64, name: &str) {
        if let Some(ino) = self.by_name.remove(&(parent, name.to_owned()))
            && let Some(node) = self.all.get_mut(&ino)
        {
            node.is = Is::Gone;
        }
    }

    /// Takes that what was `name` in `parent` is `new` in `to` now, where it
    /// stands for `is`, and gives its node if it has one.
    pub fn go(
        &mut self,
        (parent, name): (u64, &str),
        (to, new): (u64, &str),
        is: Is,
    ) -> Option<u64> {
        self.leave(to, new);
        let ino = self.by_name.remove(&(parent, name.to_owned()))?;
        let at = (to, new.to_owned());
        self.by_name.insert(at.clone(), ino);
        let node = self.all.get_mut(&ino)?;
        (node.at, node.is) = (at, is);
        for (folder, more) in [(to, true), (parent, false)] {
            if let Some(folder) = self.all.get_mut(&folder) {
                folder.within = if more { folder.within + 1 } else { folder.within - 1 };
            }
        }
        Some(ino)
    }

    /// `rows`, which are all that is in the folder `ino`, from the one after
    /// the number `after`, each with its own number.
    pub fn list<T>(
        &mut self,
        ino: u64,
        rows: Vec<(String, T)>,
        after: u64,
    ) -> Vec<(u64, String, T)> {
        let Some(node) = self.all.get_mut(&ino) else { return Vec::new() };
        let Listing { numbers, last } = &mut node.listing;
        let mut old = std::mem::take(numbers);
        let mut listed = BTreeMap::new();
        for (name, row) in rows {
            let number = old.remove(&name).unwrap_or_else(|| {
                *last += 1;
                *last
            });
            numbers.insert(name.clone(), number);
            if number > after {
                listed.insert(number, (name, row));
            }
        }
        listed.into_iter().map(|(number, (name, row))| (number, name, row)).collect()
    }
}

#[cfg(test)]
mod tests {
    use file_job::files::Kind;

    use super::{Is, Nodes, ROOT};

    #[test]
    fn a_node_goes_once_nobody_uses_it_or_what_is_in_it() {
        let mut nodes = Nodes::new(100);
        let number = nodes.find(ROOT, "1", Is::Number(1), Kind::Folder);
        let folder = nodes.find(number, "photos", Is::Real, Kind::Folder);
        assert_eq!((number, folder), (101, 102));
        assert_eq!(nodes.find(number, "photos", Is::Real, Kind::Folder), folder);
        let file = nodes.find(folder, "a.png", Is::Real, Kind::File);
        nodes.forget(folder, 2);
        nodes.forget(number, 1);
        // The way to the file.
        assert_eq!(nodes.at(file), Some((folder, "a.png")));
        assert_eq!(nodes.at(folder), Some((number, "photos")));
        nodes.forget(file, 1);
        assert_eq!((nodes.is(file), nodes.is(folder), nodes.is(number)), (None, None, None));
        nodes.forget(ROOT, 5);
        assert_eq!(nodes.is(ROOT), Some(&Is::Root));
        assert_ne!(nodes.find(ROOT, "1", Is::Number(1), Kind::Folder), number);
        assert!(nodes.by_name.len() == 1 && nodes.all[&ROOT].within == 1);
    }

    #[test]
    fn a_name_that_is_replaced_leaves_the_old_node_to_who_has_it() {
        let mut nodes = Nodes::new(0);
        let number = nodes.find(ROOT, "1", Is::Number(1), Kind::Folder);
        let old = nodes.find(number, "a.txt", Is::Real, Kind::File);
        let new = nodes.find(number, ".a.tmp", Is::Made(7), Kind::File);
        assert_eq!(nodes.go((number, ".a.tmp"), (number, "a.txt"), Is::Real), Some(new));
        assert_eq!((nodes.is(old), nodes.is(new)), (Some(&Is::Gone), Some(&Is::Real)));
        assert_eq!(nodes.find(number, "a.txt", Is::Real, Kind::File), new);
        assert_eq!(nodes.go((number, "none"), (number, "b"), Is::Real), None);
        // The old one goes without taking the name of the new one with it.
        nodes.forget(old, 1);
        assert_eq!(nodes.find(number, "a.txt", Is::Real, Kind::File), new);
        // What stands for something else, or is, is another node.
        assert_ne!(nodes.find(number, "a.txt", Is::Real, Kind::Folder), new);
        assert_ne!(nodes.find(number, "a.txt", Is::Made(8), Kind::File), new);
    }

    #[test]
    fn a_listing_goes_on_after_what_was_removed() {
        let mut nodes = Nodes::new(0);
        let rows = |names: &[&str]| names.iter().map(|name| ((*name).to_owned(), ())).collect();
        let names = |listed: Vec<(u64, String, ())>| {
            listed.into_iter().map(|(number, name, ())| (number, name)).collect::<Vec<_>>()
        };
        let all = names(nodes.list(ROOT, rows(&["a", "b", "c", "d"]), 0));
        assert_eq!(all.last(), Some(&(4, "d".into())));
        // Two were read and removed, one came.
        let on = names(nodes.list(ROOT, rows(&["e", "c", "d"]), 2));
        assert_eq!(on, [(3, "c".into()), (4, "d".into()), (5, "e".into())]);
        assert_eq!(nodes.list(ROOT, rows(&["e", "c", "d"]), 5), []);
        assert_eq!(nodes.list(99, rows(&["a"]), 0), []);
    }
}
