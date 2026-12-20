// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What changed between two versions of a `Keys`, found by the nodes they
//! share instead of by comparing keys.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use super::Keys;
use super::node::Node;

/// A node of the newer tree, with the position of its first key.
struct Placed<'a, K> {
    start: usize,
    node: &'a Arc<Node<K>>,
}

impl<K> Keys<K> {
    /// The positions of `self` whose keys are not in a piece that `older`
    /// holds too, as ranges in order, or `None` when the two lists do not
    /// come from one another by inserts, removals and moves, as lists made
    /// separately do not. It reads only the pieces that differ, so it takes
    /// time in proportion to the change, not to the length.
    ///
    /// A key outside the ranges is in `older` too, perhaps at another
    /// position. A range may hold a few keys that did not change, the
    /// others of the piece that did, at most 64 for each change. A key that
    /// `older` has and `self` lacks is in none of the ranges; it is among
    /// the ranges of `older.changes_since(self)`.
    #[must_use]
    pub fn changes_since(&self, older: &Keys<K>) -> Option<Vec<Range<usize>>> {
        if self.family != older.family {
            return None;
        }
        let mut news = vec![Placed { start: 0, node: &self.root }];
        let mut olds = vec![&older.root];
        let (mut news_height, mut olds_height) = (self.root.height(), older.root.height());
        // A list one level taller than the other has its top nodes' children
        // compared with the shorter list's top node.
        while news_height > olds_height {
            news = children_of(news);
            news_height -= 1;
        }
        while olds_height > news_height {
            olds = olds.into_iter().flat_map(node_children).collect();
            olds_height -= 1;
        }
        let mut changed = Vec::new();
        loop {
            let new_nodes: HashSet<*const Node<K>> =
                news.iter().map(|placed| Arc::as_ptr(placed.node)).collect();
            let old_nodes: HashSet<*const Node<K>> =
                olds.iter().map(|node| Arc::as_ptr(node)).collect();
            news.retain(|placed| !old_nodes.contains(&Arc::as_ptr(placed.node)));
            olds.retain(|node| !new_nodes.contains(&Arc::as_ptr(node)));
            if news_height == 0 {
                changed.extend(
                    news.iter().map(|placed| placed.start..placed.start + placed.node.len()),
                );
                return Some(coalesce(changed));
            }
            if news.is_empty() {
                return Some(changed);
            }
            news = children_of(news);
            olds = olds.into_iter().flat_map(node_children).collect();
            news_height -= 1;
        }
    }
}

/// The children of each node, with their positions.
fn children_of<K>(nodes: Vec<Placed<'_, K>>) -> Vec<Placed<'_, K>> {
    let mut children = Vec::new();
    for Placed { start, node } in nodes {
        let Node::Branch(below) = &**node else { continue };
        let mut at = start;
        for child in below {
            children.push(Placed { start: at, node: &child.node });
            at += child.len;
        }
    }
    children
}

/// The nodes below `node`, none for a leaf.
fn node_children<K>(node: &Arc<Node<K>>) -> impl Iterator<Item = &Arc<Node<K>>> {
    match &**node {
        Node::Leaf(_) => [].iter(),
        Node::Branch(children) => children.iter(),
    }
    .map(|child| &child.node)
}

/// `ranges`, in order, with each range that touches the next one made one.
fn coalesce(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut joined: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match joined.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => joined.push(range),
        }
    }
    joined
}
