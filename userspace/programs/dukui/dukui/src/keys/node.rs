// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tree under a `Keys`: a counted B-tree of chunks, whose nodes are
//! shared between versions and copied on the path of a change.
//!
//! A leaf holds up to `LEAF_MAX` keys; a branch holds up to `BRANCH_MAX`
//! children, each with the number of keys below it and a copy of its first
//! key, so a search by order descends without looking into the children it
//! passes. Every node but the root holds at least a quarter of its
//! maximum: a node that falls below joins its neighbor and, when the two are
//! too large for one node, splits again into halves. A million keys sit in
//! a tree four levels deep.

use std::sync::Arc;

/// The most keys a leaf holds.
pub(super) const LEAF_MAX: usize = 64;
pub(super) const LEAF_MIN: usize = LEAF_MAX / 4;
/// The most children a branch holds.
pub(super) const BRANCH_MAX: usize = 16;
pub(super) const BRANCH_MIN: usize = BRANCH_MAX / 4;

/// A piece of the sequence: keys, or the pieces that hold them.
#[derive(Clone)]
pub(super) enum Node<K> {
    Leaf(Vec<K>),
    Branch(Vec<Child<K>>),
}

/// A node below a branch, with what the branch needs to find its way.
#[derive(Clone)]
pub(super) struct Child<K> {
    pub(super) node: Arc<Node<K>>,
    /// How many keys the node holds.
    pub(super) len: usize,
    /// The node's first key.
    pub(super) first: K,
}

impl<K: Clone> Child<K> {
    /// The child for `node`, which holds at least one key.
    pub(super) fn new(node: Arc<Node<K>>) -> Child<K> {
        let (len, first) = (node.len(), node.first().clone());
        Child { node, len, first }
    }

    /// Reads the length and first key again after the node changed.
    fn refresh(&mut self) {
        self.len = self.node.len();
        self.first = self.node.first().clone();
    }
}

impl<K> Node<K> {
    /// How many keys the node holds.
    pub(super) fn len(&self) -> usize {
        match self {
            Node::Leaf(keys) => keys.len(),
            Node::Branch(children) => children.iter().map(|child| child.len).sum(),
        }
    }

    /// The node's first key; the node holds one.
    fn first(&self) -> &K {
        match self {
            Node::Leaf(keys) => &keys[0],
            Node::Branch(children) => &children[0].first,
        }
    }

    /// The number of levels below this node.
    pub(super) fn height(&self) -> usize {
        match self {
            Node::Leaf(_) => 0,
            Node::Branch(children) => 1 + children[0].node.height(),
        }
    }

    /// The key at `index`, which is below `len()`.
    pub(super) fn get(&self, mut index: usize) -> &K {
        match self {
            Node::Leaf(keys) => &keys[index],
            Node::Branch(children) => {
                let (slot, inside) = locate(children, &mut index);
                children[slot].node.get(inside)
            }
        }
    }

    /// How many keys, from the front, satisfy `before`, which holds for
    /// a prefix of the keys and for no key after it.
    pub(super) fn partition_point(&self, before: &impl Fn(&K) -> bool) -> usize {
        match self {
            Node::Leaf(keys) => keys.partition_point(|key| before(key)),
            Node::Branch(children) => {
                let passed = children.partition_point(|child| before(&child.first));
                let Some(last) = passed.checked_sub(1) else { return 0 };
                let skipped: usize = children[..last].iter().map(|child| child.len).sum();
                skipped + children[last].node.partition_point(before)
            }
        }
    }
}

impl<K: Clone> Node<K> {
    /// A tree of `keys`, in order, whose nodes are filled evenly.
    pub(super) fn build(keys: Vec<K>) -> Node<K> {
        if keys.len() <= LEAF_MAX {
            return Node::Leaf(keys);
        }
        let leaves = even_chunks(keys, LEAF_MAX)
            .into_iter()
            .map(|chunk| Child::new(Arc::new(Node::Leaf(chunk))))
            .collect();
        Node::raise(leaves)
    }

    /// A branch over `level`, with as many levels of branches between as it
    /// takes to keep each within `BRANCH_MAX` children.
    fn raise(mut level: Vec<Child<K>>) -> Node<K> {
        while level.len() > BRANCH_MAX {
            level = even_chunks(level, BRANCH_MAX)
                .into_iter()
                .map(|chunk| Child::new(Arc::new(Node::Branch(chunk))))
                .collect();
        }
        Node::Branch(level)
    }

    /// Puts `key` at `index`, which is at most `len()`. Returns the right
    /// half of the node when it grew past its maximum and had to split.
    pub(super) fn insert(&mut self, mut index: usize, key: K) -> Option<Node<K>> {
        match self {
            Node::Leaf(keys) => {
                keys.insert(index, key);
                (keys.len() > LEAF_MAX).then(|| Node::Leaf(keys.split_off(keys.len() / 2)))
            }
            Node::Branch(children) => {
                let (slot, inside) = locate(children, &mut index);
                let split = Arc::make_mut(&mut children[slot].node).insert(inside, key);
                children[slot].refresh();
                if let Some(right) = split {
                    children.insert(slot + 1, Child::new(Arc::new(right)));
                }
                (children.len() > BRANCH_MAX)
                    .then(|| Node::Branch(children.split_off(children.len() / 2)))
            }
        }
    }

    /// Takes the key at `index`, which is below `len()`. A node left with
    /// too little is joined to its neighbor by the branch above it.
    pub(super) fn remove(&mut self, mut index: usize) -> K {
        match self {
            Node::Leaf(keys) => keys.remove(index),
            Node::Branch(children) => {
                let (slot, inside) = locate(children, &mut index);
                let key = Arc::make_mut(&mut children[slot].node).remove(inside);
                if children[slot].node.is_underfull() {
                    join_with_neighbor(children, slot);
                } else {
                    children[slot].refresh();
                }
                key
            }
        }
    }

    fn is_underfull(&self) -> bool {
        match self {
            Node::Leaf(keys) => keys.len() < LEAF_MIN,
            Node::Branch(children) => children.len() < BRANCH_MIN,
        }
    }

    /// This node and `next`, which is of the same kind, as one node, or as
    /// two of equal size when they are too large for one.
    fn merged(self, next: Node<K>) -> Vec<Node<K>> {
        match (self, next) {
            (Node::Leaf(mut keys), Node::Leaf(more)) => {
                keys.extend(more);
                halves_if_over(keys, LEAF_MAX).into_iter().map(Node::Leaf).collect()
            }
            (Node::Branch(mut children), Node::Branch(more)) => {
                children.extend(more);
                halves_if_over(children, BRANCH_MAX).into_iter().map(Node::Branch).collect()
            }
            _ => unreachable!("the children of one branch are all leaves or all branches"),
        }
    }
}

/// The child that holds the key at `index`, and the key's index in it. An
/// index equal to the length is the end of the last child.
fn locate<K>(children: &[Child<K>], index: &mut usize) -> (usize, usize) {
    for (slot, child) in children.iter().enumerate() {
        if *index < child.len {
            return (slot, *index);
        }
        *index -= child.len;
    }
    let last = children.len() - 1;
    (last, children[last].len)
}

/// Joins the underfull child at `slot` to a neighbor.
fn join_with_neighbor<K: Clone>(children: &mut Vec<Child<K>>, slot: usize) {
    // A branch that holds a single child is the root, which the tree
    // replaces by that child as soon as the call returns.
    let first = if slot > 0 { slot - 1 } else { slot };
    let left = take_node(children.remove(first));
    let right = take_node(children.remove(first));
    let joined = left.merged(right).into_iter();
    children.splice(first..first, joined.map(|node| Child::new(Arc::new(node))));
}

/// The node, copied out of the tree when another version still shares it.
fn take_node<K: Clone>(child: Child<K>) -> Node<K> {
    Arc::try_unwrap(child.node).unwrap_or_else(|shared| (*shared).clone())
}

/// `items` as one piece, or as two of equal size when they exceed `max`.
fn halves_if_over<T>(mut items: Vec<T>, max: usize) -> Vec<Vec<T>> {
    if items.len() <= max {
        return vec![items];
    }
    let tail = items.split_off(items.len() / 2);
    vec![items, tail]
}

/// `items` in the fewest pieces of at most `max` items, which differ in
/// size by at most one.
fn even_chunks<T>(items: Vec<T>, max: usize) -> Vec<Vec<T>> {
    let pieces = items.len().div_ceil(max);
    let (size, larger) = (items.len() / pieces, items.len() % pieces);
    let mut items = items.into_iter();
    (0..pieces)
        .map(|piece| items.by_ref().take(size + usize::from(piece < larger)).collect())
        .collect()
}
