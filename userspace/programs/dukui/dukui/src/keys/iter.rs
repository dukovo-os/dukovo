// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The iterator over a `Keys`.

use std::iter::FusedIterator;
use std::slice;

use super::node::{Child, Node};

/// The keys of a [`Keys`](super::Keys) in order, by reference.
pub struct Iter<'a, K> {
    /// The children still to visit of each branch on the way down to the
    /// leaf being read, the outermost first.
    branches: Vec<slice::Iter<'a, Child<K>>>,
    leaf: slice::Iter<'a, K>,
    remaining: usize,
}

impl<'a, K> Iter<'a, K> {
    pub(super) fn new(root: &'a Node<K>, len: usize) -> Iter<'a, K> {
        let mut iter = Iter { branches: Vec::new(), leaf: [].iter(), remaining: len };
        iter.enter(root);
        iter
    }

    fn enter(&mut self, node: &'a Node<K>) {
        match node {
            Node::Leaf(keys) => self.leaf = keys.iter(),
            Node::Branch(children) => self.branches.push(children.iter()),
        }
    }
}

impl<'a, K> Iterator for Iter<'a, K> {
    type Item = &'a K;

    fn next(&mut self) -> Option<&'a K> {
        loop {
            if let Some(key) = self.leaf.next() {
                self.remaining -= 1;
                return Some(key);
            }
            match self.branches.last_mut()?.next() {
                Some(child) => self.enter(&child.node),
                None => {
                    self.branches.pop();
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl<K> ExactSizeIterator for Iter<'_, K> {}

impl<K> FusedIterator for Iter<'_, K> {}

impl<K> Clone for Iter<'_, K> {
    fn clone(&self) -> Self {
        Iter { branches: self.branches.clone(), leaf: self.leaf.clone(), remaining: self.remaining }
    }
}
