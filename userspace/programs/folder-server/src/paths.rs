// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Numbers for the files of a server that knows files by path alone.
//!
//! The kernel holds a file by its number, which stays while the file is
//! renamed. A node is its name in its folder's node, so a folder that is
//! renamed takes with it all that is in it, in one step.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::{Errno, ROOT};

struct Node {
    /// The folder it is in, and its name there. None for the root, and for
    /// a file that is gone from its path while somebody holds it.
    place: Option<(u64, OsString)>,
    /// What the kernel holds, or held once, in it.
    children: HashMap<OsString, u64>,
    /// How many times the kernel was given it and did not let go.
    given: u64,
    /// Whether it was renamed since the kernel was given it.
    has_moved: bool,
}

/// The files of a place that the kernel holds, by path.
pub struct Paths {
    nodes: HashMap<u64, Node>,
    last: u64,
}

impl Default for Paths {
    fn default() -> Paths {
        Paths::new()
    }
}

impl Paths {
    /// The root alone, whose path is empty.
    #[must_use]
    pub fn new() -> Paths {
        let root = Node { place: None, children: HashMap::new(), given: 0, has_moved: false };
        Paths { nodes: HashMap::from([(ROOT, root)]), last: ROOT }
    }

    /// The path of node `node`, from the root on.
    ///
    /// # Errors
    ///
    /// `ENOENT` when the kernel never had it, or it is gone from its path.
    pub fn path(&self, node: u64) -> Result<PathBuf, Errno> {
        let mut names = Vec::new();
        let mut at = node;
        while at != ROOT {
            let (folder, name) =
                self.nodes.get(&at).and_then(|node| node.place.as_ref()).ok_or(libc::ENOENT)?;
            names.push(name);
            at = *folder;
        }
        Ok(names.into_iter().rev().collect())
    }

    /// The folder that node `node` is in, and its name there. None for the
    /// root, and for what is gone from its path.
    #[must_use]
    pub fn place(&self, node: u64) -> Option<(u64, &OsStr)> {
        let (folder, name) = self.nodes.get(&node)?.place.as_ref()?;
        Some((*folder, name))
    }

    /// The number that the kernel holds of `name` in `folder`.
    #[must_use]
    pub fn at(&self, folder: u64, name: &OsStr) -> Option<u64> {
        self.nodes.get(&folder)?.children.get(name).copied()
    }

    /// The path of the folder that node `node` is in, and whether both were
    /// there for as long as the kernel has them: who follows a path may have
    /// come by the old one. For [`Links::text`](crate::Links::text).
    #[must_use]
    pub fn folder(&self, node: u64) -> Option<(PathBuf, bool)> {
        let mut has_moved = false;
        let mut at = node;
        while at != ROOT {
            let node = self.nodes.get(&at)?;
            has_moved |= node.has_moved;
            at = node.place.as_ref()?.0;
        }
        Some((self.path(self.place(node)?.0).ok()?, !has_moved))
    }

    /// The path that `name` has, or would have, in folder `folder`.
    ///
    /// # Errors
    ///
    /// As [`Paths::path`].
    pub fn path_in(&self, folder: u64, name: &OsStr) -> Result<PathBuf, Errno> {
        Ok(self.path(folder)?.join(name))
    }

    /// The number of `name` in `folder`, given to the kernel once more.
    pub fn give(&mut self, folder: u64, name: &OsStr) -> u64 {
        if let Some(&known) = self.nodes.get(&folder).and_then(|node| node.children.get(name))
            && let Some(node) = self.nodes.get_mut(&known)
        {
            node.given += 1;
            return known;
        }
        self.last += 1;
        let place = Some((folder, name.to_owned()));
        let node = Node { place, children: HashMap::new(), given: 1, has_moved: false };
        self.nodes.insert(self.last, node);
        if let Some(folder) = self.nodes.get_mut(&folder) {
            folder.children.insert(name.to_owned(), self.last);
        }
        self.last
    }

    /// The kernel lets go of node `node`, which it was given `count` times.
    pub fn forget(&mut self, node: u64, count: u64) {
        if let Some(held) = self.nodes.get_mut(&node) {
            held.given = held.given.saturating_sub(count);
        }
        self.drop_unheld(node);
    }

    /// `name` in `folder` is removed, or replaced by another file.
    pub fn removed(&mut self, folder: u64, name: &OsStr) {
        let child = self.nodes.get_mut(&folder).and_then(|node| node.children.remove(name));
        if let Some(child) = child {
            if let Some(node) = self.nodes.get_mut(&child) {
                node.place = None;
            }
            self.drop_unheld(child);
            self.drop_unheld(folder);
        }
    }

    /// Whether folder `folder` is what is at `from`, a folder and a name in
    /// it, or is in that: nothing can move into itself, whatever a server
    /// says.
    #[must_use]
    pub fn is_within(&self, folder: u64, from: (u64, &OsStr)) -> bool {
        let moves = self.nodes.get(&from.0).and_then(|node| node.children.get(from.1));
        let above = |at: &u64| self.nodes.get(at)?.place.as_ref().map(|(above, _)| *above);
        moves.is_some_and(|moves| std::iter::successors(Some(folder), above).any(|at| at == *moves))
    }

    /// What was at `from`, a folder and a name in it, is at `to` now, in
    /// place of what was there. Nothing moves [within](Paths::is_within)
    /// itself.
    pub fn moved(&mut self, from: (u64, &OsStr), to: (u64, &OsStr)) {
        if from == to || self.is_within(to.0, from) {
            return;
        }
        self.removed(to.0, to.1);
        let Some(node) = self.nodes.get_mut(&from.0).and_then(|node| node.children.remove(from.1))
        else {
            return;
        };
        if let Some(moved) = self.nodes.get_mut(&node) {
            moved.place = Some((to.0, to.1.to_owned()));
            moved.has_moved = true;
        }
        if let Some(folder) = self.nodes.get_mut(&to.0) {
            folder.children.insert(to.1.to_owned(), node);
        }
        self.drop_unheld(from.0);
    }

    /// Drops node `node` if the kernel holds neither it nor anything in it,
    /// and then the folders above it for which that is so.
    fn drop_unheld(&mut self, node: u64) {
        let mut at = node;
        while at != ROOT
            && self.nodes.get(&at).is_some_and(|node| node.given == 0 && node.children.is_empty())
            && let Some((folder, name)) = self.nodes.remove(&at).and_then(|node| node.place)
        {
            if let Some(folder) = self.nodes.get_mut(&folder) {
                folder.children.remove(&name);
            }
            at = folder;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_a_file_is_told_and_whether_it_was_moved() {
        let mut paths = Paths::new();
        let music = paths.give(ROOT, OsStr::new("music"));
        let song = paths.give(music, OsStr::new("song"));
        assert_eq!(paths.folder(song), Some(("music".into(), true)));
        assert_eq!(paths.folder(music), Some((PathBuf::new(), true)));
        assert_eq!(paths.folder(ROOT), None);
        paths.moved((ROOT, OsStr::new("music")), (ROOT, OsStr::new("old")));
        assert_eq!(paths.folder(song), Some(("old".into(), false)));
        let other = paths.give(ROOT, OsStr::new("other"));
        assert_eq!(paths.folder(other), Some((PathBuf::new(), true)));
    }

    fn name(name: &str) -> &OsStr {
        OsStr::new(name)
    }

    /// Gives each name of a path, one in the other.
    fn give(paths: &mut Paths, names: &[&str]) -> u64 {
        names.iter().fold(ROOT, |folder, one| paths.give(folder, name(one)))
    }

    fn path(paths: &Paths, node: u64) -> String {
        paths.path(node).unwrap().into_os_string().into_string().unwrap()
    }

    #[test]
    fn a_path_has_one_number_until_the_kernel_let_go_of_it() {
        let mut paths = Paths::new();
        assert_eq!(path(&paths, ROOT), "");
        let file = give(&mut paths, &["a", "b"]);
        assert_eq!(give(&mut paths, &["a", "b"]), file);
        assert_eq!(path(&paths, file), "a/b");
        paths.forget(file, 1);
        assert_eq!(path(&paths, file), "a/b");
        paths.forget(file, 1);
        assert_eq!(paths.path(file), Err(libc::ENOENT));
        assert_ne!(give(&mut paths, &["a", "b"]), file, "no number is given to another");
        paths.forget(ROOT, 5);
        assert_eq!(path(&paths, ROOT), "");
    }

    #[test]
    fn a_folder_takes_along_what_is_in_it() {
        let mut paths = Paths::new();
        let folder = give(&mut paths, &["d"]);
        let file = give(&mut paths, &["d", "e", "f"]);
        let near = give(&mut paths, &["dd"]);
        let replaced = give(&mut paths, &["x"]);
        paths.moved((ROOT, name("d")), (ROOT, name("x")));
        assert_eq!(path(&paths, folder), "x");
        assert_eq!(path(&paths, file), "x/e/f");
        assert_eq!(path(&paths, near), "dd");
        assert_eq!(paths.path(replaced), Err(libc::ENOENT));
        // The last hold on what was replaced leaves the new one alone.
        paths.forget(replaced, 1);
        assert_eq!(give(&mut paths, &["x"]), folder);
        paths.moved((ROOT, name("x")), (ROOT, name("x")));
        assert_eq!(path(&paths, folder), "x");
    }

    #[test]
    fn a_folder_does_not_go_into_itself() {
        let mut paths = Paths::new();
        let folder = give(&mut paths, &["d"]);
        let inner = give(&mut paths, &["d", "e"]);
        let from = (ROOT, name("d"));
        assert!(paths.is_within(folder, from) && paths.is_within(inner, from));
        assert!(!paths.is_within(ROOT, from) && !paths.is_within(ROOT, (ROOT, name("x"))));
        paths.moved(from, (inner, name("f")));
        assert_eq!((path(&paths, folder), path(&paths, inner)), ("d".into(), "d/e".into()));
    }

    #[test]
    fn what_is_removed_has_no_path_and_a_new_file_there_is_another() {
        let mut paths = Paths::new();
        let old = give(&mut paths, &["f"]);
        paths.removed(ROOT, name("f"));
        assert_eq!(paths.path(old), Err(libc::ENOENT));
        let new = give(&mut paths, &["f"]);
        assert_ne!(new, old);
        paths.forget(old, 1);
        assert_eq!(path(&paths, new), "f");
    }

    #[test]
    fn a_folder_is_kept_for_what_the_kernel_holds_in_it_and_no_longer() {
        let mut paths = Paths::new();
        let folder = give(&mut paths, &["a"]);
        let file = paths.give(folder, name("b"));
        paths.forget(folder, 1);
        assert_eq!(path(&paths, file), "a/b");
        paths.forget(file, 1);
        assert_eq!(paths.nodes.len(), 1, "the root alone is left");
    }
}
