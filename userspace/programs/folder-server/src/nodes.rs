// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers by which the kernel holds the folders and files of a tree.
//!
//! Each place numbers its own nodes, and two places may use one number, so
//! a node of the tree gets another, from a range that no server of the same
//! connection had before.

use std::collections::HashMap;

use crate::tree::{FolderId, PlaceId};

/// What a number stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Node {
    /// A folder above the places.
    Folder(FolderId),
    /// A node of a place, by the place's number of it.
    In(PlaceId, u64),
}

/// The nodes the kernel holds.
pub(crate) struct Nodes {
    /// Each with how many times the kernel was given it.
    held: HashMap<u64, (Node, u64)>,
    numbers: HashMap<Node, u64>,
    next: u64,
}

impl Nodes {
    /// None yet; the first is numbered `first`.
    pub(crate) fn new(first: u64) -> Nodes {
        Nodes { held: HashMap::new(), numbers: HashMap::new(), next: first }
    }

    pub(crate) fn get(&self, number: u64) -> Option<Node> {
        self.held.get(&number).map(|&(node, _)| node)
    }

    /// The number of `node`, given to the kernel once more.
    pub(crate) fn give(&mut self, node: Node) -> u64 {
        let number = *self.numbers.entry(node).or_insert(self.next);
        if number == self.next {
            self.next += 1;
        }
        self.held.entry(number).or_insert((node, 0)).1 += 1;
        number
    }

    /// The kernel lets go of `count` of the times it was given `number`.
    /// Returns what it stands for.
    pub(crate) fn forget(&mut self, number: u64, count: u64) -> Option<Node> {
        let (node, held) = self.held.get_mut(&number)?;
        let node = *node;
        *held = held.saturating_sub(count);
        if *held == 0 {
            self.held.remove(&number);
            self.numbers.remove(&node);
        }
        Some(node)
    }

    /// Whether the kernel holds none.
    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_stands_for_one_node_until_the_kernel_let_go_of_it() {
        let mut nodes = Nodes::new(100);
        let (one, other) = (Node::In(PlaceId(1), 5), Node::In(PlaceId(2), 5));
        assert_eq!([nodes.give(one), nodes.give(other), nodes.give(one)], [100, 101, 100]);
        assert_eq!(nodes.forget(100, 1), Some(one));
        assert_eq!(nodes.get(100), Some(one));
        assert_eq!(nodes.forget(100, 1), Some(one));
        assert_eq!(nodes.get(100), None);
        // A number is never given again.
        assert_eq!(nodes.give(one), 102);
        assert_eq!(nodes.forget(7, 1), None, "one of an earlier server's");
        nodes.forget(101, 1);
        nodes.forget(102, 1);
        assert!(nodes.is_empty());
    }
}
