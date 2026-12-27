// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The nodes the kernel knows of an app's `/documents`: each a number that
//! stands for a name in a folder, for as long as the kernel uses it.
//!
//! A node keeps no file and no folder open, only where it is. A folder's
//! node stays while one of what is in it does, though the kernel has given it
//! back, since the way to a file leads through it.

use std::collections::HashMap;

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

/// Which file on the disk a node is: the number of the filesystem it is on
/// and its own there. The folders that are only here have none.
pub type OnDisk = Option<(u64, u64)>;

/// A node.
#[derive(Debug)]
struct Node {
    /// The folder it is in, and what it is called there.
    at: (u64, String),
    is: Is,
    kind: Kind,
    file: OnDisk,
    /// How often the kernel was told of it and has not given it back.
    known: u64,
    /// How many nodes are in it.
    within: u64,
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
        let at = (0, String::new());
        let root = Node { at, is: Is::Root, kind: Kind::Folder, file: None, known: 1, within: 0 };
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
    /// was not of this `kind` or not this `file`. Whoever has an older file
    /// of that name open reads on in that one, and the kernel reads what it
    /// has open for all who have the same node.
    pub fn find(&mut self, parent: u64, name: &str, is: Is, kind: Kind, file: OnDisk) -> u64 {
        let at = (parent, name.to_owned());
        if let Some(ino) = self.by_name.get(&at)
            && let Some(node) = self.all.get_mut(ino)
            && (&node.is, node.kind, node.file) == (&is, kind, file)
        {
            node.known += 1;
            return *ino;
        }
        self.leave(parent, name);
        self.last += 1;
        let ino = self.last;
        let node = Node { at: at.clone(), is, kind, file, known: 1, within: 0 };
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
                parent.within = parent.within.saturating_sub(1);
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
    /// stands for `is` and is `file`, and gives its node if it has one.
    pub fn go(
        &mut self,
        (parent, name): (u64, &str),
        (to, new): (u64, &str),
        is: Is,
        file: OnDisk,
    ) -> Option<u64> {
        self.leave(to, new);
        let ino = self.by_name.remove(&(parent, name.to_owned()))?;
        let at = (to, new.to_owned());
        self.by_name.insert(at.clone(), ino);
        let node = self.all.get_mut(&ino)?;
        (node.at, node.is, node.file) = (at, is, file);
        for (folder, more) in [(to, true), (parent, false)] {
            if let Some(folder) = self.all.get_mut(&folder) {
                folder.within =
                    if more { folder.within + 1 } else { folder.within.saturating_sub(1) };
            }
        }
        Some(ino)
    }
}

#[cfg(test)]
mod tests {
    use file_job::files::Kind;

    use super::{Is, Nodes, OnDisk, ROOT};

    const FOLDER: OnDisk = Some((1, 10));
    const ONE: OnDisk = Some((1, 11));
    const TWO: OnDisk = Some((1, 12));

    #[test]
    fn a_node_goes_once_nobody_uses_it_or_what_is_in_it() {
        let mut nodes = Nodes::new(100);
        let number = nodes.find(ROOT, "1", Is::Number(1), Kind::Folder, None);
        let folder = nodes.find(number, "photos", Is::Real, Kind::Folder, FOLDER);
        assert_eq!((number, folder), (101, 102));
        assert_eq!(nodes.find(number, "photos", Is::Real, Kind::Folder, FOLDER), folder);
        let file = nodes.find(folder, "a.png", Is::Real, Kind::File, ONE);
        nodes.forget(folder, 2);
        nodes.forget(number, 1);
        // The way to the file.
        assert_eq!(nodes.at(file), Some((folder, "a.png")));
        assert_eq!(nodes.at(folder), Some((number, "photos")));
        nodes.forget(file, 1);
        assert_eq!((nodes.is(file), nodes.is(folder), nodes.is(number)), (None, None, None));
        nodes.forget(ROOT, 5);
        assert_eq!(nodes.is(ROOT), Some(&Is::Root));
        assert_ne!(nodes.find(ROOT, "1", Is::Number(1), Kind::Folder, None), number);
        assert!(nodes.by_name.len() == 1 && nodes.all[&ROOT].within == 1);
    }

    #[test]
    fn a_name_that_is_replaced_leaves_the_old_node_to_who_has_it() {
        let mut nodes = Nodes::new(0);
        let number = nodes.find(ROOT, "1", Is::Number(1), Kind::Folder, None);
        let old = nodes.find(number, "a.txt", Is::Real, Kind::File, ONE);
        let new = nodes.find(number, ".a.tmp", Is::Made(7), Kind::File, FOLDER);
        assert_eq!(nodes.go((number, ".a.tmp"), (number, "a.txt"), Is::Real, TWO), Some(new));
        assert_eq!((nodes.is(old), nodes.is(new)), (Some(&Is::Gone), Some(&Is::Real)));
        assert_eq!(nodes.find(number, "a.txt", Is::Real, Kind::File, TWO), new);
        assert_eq!(nodes.go((number, "none"), (number, "b"), Is::Real, ONE), None);
        // The old one goes without taking the name of the new one with it.
        nodes.forget(old, 1);
        assert_eq!(nodes.find(number, "a.txt", Is::Real, Kind::File, TWO), new);
        // Another file of that name, what stands for something else, or is,
        // is another node.
        let other = nodes.find(number, "a.txt", Is::Real, Kind::File, ONE);
        assert_eq!((other == new, nodes.is(new)), (false, Some(&Is::Gone)));
        assert_ne!(nodes.find(number, "a.txt", Is::Real, Kind::Folder, TWO), new);
        assert_ne!(nodes.find(number, "a.txt", Is::Made(8), Kind::File, TWO), new);
    }
}
