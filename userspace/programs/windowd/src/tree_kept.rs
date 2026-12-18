// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The last tree a window's program described, kept for the tests that
//! ask for it (`dukovo_test_input_v1`, ADR 1039). Only a windowd built
//! with the feature `test-input` has this module: a release windowd
//! reads none of the updates it passes on (dukovo-accessibility(7)).
//!
//! The first update after a program is asked for its tree holds the
//! whole tree, with a `root`, and each later one only the nodes that
//! changed. [`Kept`] puts them together: a node sent again replaces the
//! one of its number, a `root` starts the tree over, and a node the
//! root no longer reaches is dropped, as a reader drops it. The tree is
//! bounded as the reader's is: a node past the reader's [`NODES_MOST`]
//! is dropped, and a tree that comes to more than [`KEPT_MOST`] bytes is
//! dropped whole, and kept again from the next whole tree.

use std::collections::{BTreeMap, BTreeSet};

use reading::tree::NODES_MOST;
use serde_json::{Map, Value, json};
use window_protocols::accessibility::{PIECES_MOST, UPDATE_MOST};

/// How many bytes of nodes are kept for one window: what an update of
/// all its pieces may hold.
pub const KEPT_MOST: usize = UPDATE_MOST as usize * PIECES_MOST as usize;

/// A node, with the bytes its JSON takes.
#[derive(Debug)]
struct Node {
    json: Value,
    size: usize,
}

/// What is kept of one window's tree.
#[derive(Debug, Default)]
pub struct Kept {
    /// The bytes of the update that is being sent in pieces, which are
    /// read when its last piece comes.
    pending: Vec<u8>,
    /// Whether a piece of that update was dropped, and so is the rest
    /// of it.
    torn: bool,
    root: Option<u64>,
    focus: Option<u64>,
    nodes: BTreeMap<u64, Node>,
    /// The bytes all the nodes take.
    bytes: usize,
}

impl Kept {
    /// Forgets the tree and the update that was coming.
    pub fn clear(&mut self) {
        *self = Kept::default();
    }

    /// Forgets the tree for a piece of an update that was lost, the
    /// `last` or not: the tree that comes after it is not the
    /// program's. The rest of the update is dropped as it comes.
    pub fn lose(&mut self, last: bool) {
        *self = Kept { torn: !last, ..Kept::default() };
    }

    /// Whether a piece of `size` bytes of the update that is coming can
    /// be kept: no piece of it was dropped, and it is no larger than an
    /// update may be with it. A piece that cannot is dropped unread.
    pub fn fits(&self, size: usize) -> bool {
        !self.torn && self.pending.len() + size <= KEPT_MOST
    }

    /// Takes in a piece of an update that is not its last. A piece that
    /// would make the update larger than it may be is dropped with the
    /// rest of the update.
    pub fn piece(&mut self, bytes: &[u8]) {
        if self.torn {
            return;
        }
        if !self.fits(bytes.len()) {
            self.torn = true;
            self.pending = Vec::new();
            return;
        }
        self.pending.extend_from_slice(bytes);
    }

    /// Takes in the last piece of an update, `bytes`, and puts the
    /// update with the pieces before it into the tree. An update that
    /// is no JSON object, or whose pieces were dropped, changes
    /// nothing.
    pub fn last(&mut self, bytes: &[u8]) {
        let fits = self.fits(bytes.len());
        let mut whole = core::mem::take(&mut self.pending);
        self.torn = false;
        whole.extend_from_slice(bytes);
        if fits && let Ok(Value::Object(update)) = serde_json::from_slice(&whole) {
            self.apply(&update);
        }
    }

    /// Puts `update` into the tree.
    fn apply(&mut self, update: &Map<String, Value>) {
        if let Some(root) = update.get("root").and_then(Value::as_u64) {
            self.nodes.clear();
            self.bytes = 0;
            self.root = Some(root);
            self.focus = None;
        }
        if let Some(focus) = update.get("focus").and_then(Value::as_u64) {
            self.focus = Some(focus);
        }
        let nodes = update.get("nodes").and_then(Value::as_array).into_iter().flatten();
        for node in nodes {
            let Some(id) = node.get("id").and_then(Value::as_u64) else { continue };
            let was = self.nodes.get(&id).map(|node| node.size);
            // A node past the most is dropped, as the reader drops it.
            if was.is_none() && self.nodes.len() >= NODES_MOST {
                continue;
            }
            let size = node.to_string().len();
            self.bytes = self.bytes - was.unwrap_or(0) + size;
            self.nodes.insert(id, Node { json: node.clone(), size });
        }
        self.drop_unreached();
        if self.bytes > KEPT_MOST {
            self.clear();
        }
    }

    /// Drops the nodes the root does not reach through the `children`
    /// of the nodes above it. With no root, no node is reached.
    fn drop_unreached(&mut self) {
        let mut reached = BTreeSet::new();
        let mut next: Vec<u64> = self.root.into_iter().collect();
        while let Some(id) = next.pop() {
            let Some(node) = self.nodes.get(&id) else { continue };
            if !reached.insert(id) {
                continue;
            }
            let children = node.json.get("children").and_then(Value::as_array);
            next.extend(children.into_iter().flatten().filter_map(Value::as_u64));
        }
        let mut dropped = 0;
        self.nodes.retain(|id, node| {
            let reachable = reached.contains(id);
            dropped += if reachable { 0 } else { node.size };
            reachable
        });
        self.bytes -= dropped;
    }

    /// The tree as an update that holds all of it, as JSON text, if a
    /// whole tree came: its `root`, its `focus` where it has one, and
    /// each node the root reaches, by number.
    pub fn whole(&self) -> Option<String> {
        let root = self.root?;
        let nodes: Vec<&Value> = self.nodes.values().map(|node| &node.json).collect();
        let mut tree = json!({ "root": root, "nodes": nodes });
        if let (Some(focus), Some(tree)) = (self.focus, tree.as_object_mut()) {
            tree.insert("focus".to_owned(), json!(focus));
        }
        Some(tree.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(updates: &[&str]) -> Kept {
        let mut kept = Kept::default();
        for update in updates {
            kept.last(update.as_bytes());
        }
        kept
    }

    fn whole(kept: &Kept) -> Value {
        serde_json::from_str(&kept.whole().expect("no tree")).unwrap()
    }

    const FIRST: &str = r#"{"root":1,"focus":2,"nodes":[
        {"id":1,"role":"window","name":"W","children":[2,3]},
        {"id":2,"role":"button","name":"OK"},
        {"id":3,"role":"button","name":"Cancel"}]}"#;

    #[test]
    fn no_update_is_no_tree() {
        assert_eq!(Kept::default().whole(), None);
    }

    #[test]
    fn a_whole_tree_is_kept_as_it_came() {
        let tree = whole(&kept(&[FIRST]));
        assert_eq!(tree["root"], 1);
        assert_eq!(tree["focus"], 2);
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 3);
        assert_eq!(tree["nodes"][1]["name"], "OK");
    }

    #[test]
    fn a_node_sent_again_replaces_the_one_of_its_number() {
        let tree = whole(&kept(&[FIRST, r#"{"nodes":[{"id":2,"role":"button","name":"Yes"}]}"#]));
        assert_eq!(tree["nodes"][1]["name"], "Yes");
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 3);
        assert_eq!(tree["focus"], 2);
    }

    #[test]
    fn a_focus_that_changed_is_kept() {
        let tree = whole(&kept(&[FIRST, r#"{"focus":3}"#]));
        assert_eq!(tree["focus"], 3);
    }

    #[test]
    fn a_node_the_root_no_longer_reaches_is_dropped() {
        let tree = whole(&kept(&[
            FIRST,
            r#"{"nodes":[{"id":1,"role":"window","name":"W","children":[2]}]}"#,
        ]));
        let ids: Vec<u64> =
            tree["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [1, 2]);
    }

    #[test]
    fn the_nodes_of_an_update_may_come_before_their_parent() {
        let tree = whole(&kept(&[
            r#"{"root":1,"nodes":[{"id":4,"role":"label"},{"id":1,"role":"window","children":[4]}]}"#,
        ]));
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_new_root_starts_the_tree_over() {
        let tree = whole(&kept(&[
            FIRST,
            r#"{"root":7,"nodes":[{"id":7,"role":"window","name":"Again"}]}"#,
        ]));
        assert_eq!(tree["root"], 7);
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 1);
        assert!(tree.get("focus").is_none());
    }

    #[test]
    fn an_update_that_is_no_object_changes_nothing() {
        let kept = kept(&[FIRST, "[1,2]", "not json", r#"{"nodes":"no"}"#]);
        assert_eq!(whole(&kept)["nodes"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn an_update_that_came_in_pieces_is_read_whole() {
        let mut kept = Kept::default();
        let (head, tail) = FIRST.as_bytes().split_at(40);
        // A piece may end in the middle of a character.
        let (first, second) = head.split_at(17);
        kept.piece(first);
        kept.piece(second);
        assert_eq!(kept.whole(), None);
        kept.last(tail);
        assert_eq!(whole(&kept)["nodes"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn nodes_with_no_number_or_cycles_do_not_hang_or_stay() {
        let tree = whole(&kept(&[
            r#"{"root":1,"nodes":[{"role":"label"},{"id":1,"children":[2,1]},{"id":2,"children":[1]}]}"#,
        ]));
        assert_eq!(tree["nodes"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_tree_of_more_than_the_most_is_dropped() {
        let big = "x".repeat(KEPT_MOST / 2 + 1);
        let mut kept = Kept::default();
        let nodes = format!(
            r#"{{"root":1,"nodes":[{{"id":1,"children":[2]}},{{"id":2,"name":"{big}","children":[3]}},{{"id":3,"name":"{big}"}}]}}"#
        );
        // The update itself is too large to be one.
        for part in nodes.as_bytes().chunks(UPDATE_MOST as usize) {
            kept.piece(part);
        }
        kept.last(b"");
        assert_eq!(kept.whole(), None);
        // The update after it is read as any other.
        kept.last(FIRST.as_bytes());
        assert!(kept.whole().is_some());
    }

    #[test]
    fn nodes_that_add_up_to_more_than_the_most_are_dropped() {
        let big = "x".repeat(UPDATE_MOST as usize - 1000);
        let mut kept = Kept::default();
        let count = KEPT_MOST / big.len() + 2;
        let children: Vec<usize> = (2..count + 2).collect();
        let head = format!(r#"{{"root":1,"nodes":[{{"id":1,"children":{children:?}}}]}}"#);
        kept.last(head.as_bytes());
        for id in 2..count + 2 {
            let node = format!(r#"{{"nodes":[{{"id":{id},"name":"{big}"}}]}}"#);
            kept.last(node.as_bytes());
        }
        assert_eq!(kept.whole(), None);
    }

    #[test]
    fn a_tree_keeps_no_more_nodes_than_the_reader_s_most() {
        let children: Vec<usize> = (2..NODES_MOST + 100).collect();
        let mut nodes = vec![format!(r#"{{"id":1,"children":{children:?}}}"#)];
        nodes.extend(children.iter().map(|id| format!(r#"{{"id":{id}}}"#)));
        let update = format!(r#"{{"root":1,"nodes":[{}]}}"#, nodes.join(","));
        let tree = whole(&kept(&[&update]));
        assert_eq!(tree["nodes"].as_array().unwrap().len(), NODES_MOST);
        // A node sent again still takes the place of its own.
        let again = r#"{"nodes":[{"id":2,"name":"Again"}]}"#;
        let tree = whole(&kept(&[&update, again]));
        assert_eq!(tree["nodes"][1]["name"], "Again");
    }

    #[test]
    fn nodes_replaced_or_no_longer_reached_count_no_more() {
        let big = "x".repeat(KEPT_MOST / 3);
        let mut kept = Kept::default();
        kept.last(br#"{"root":1,"nodes":[{"id":1,"children":[2]}]}"#);
        // Each update sends a node of a third of the most, in place of
        // the one before it, or beside it while the root no longer
        // reaches the one before.
        for round in 0..4 {
            let node = format!(r#"{{"nodes":[{{"id":2,"name":"{big}{round}"}}]}}"#);
            kept.last(node.as_bytes());
        }
        for id in 3..7 {
            let node = format!(
                r#"{{"nodes":[{{"id":1,"children":[{id}]}},{{"id":{id},"name":"{big}"}}]}}"#
            );
            kept.last(node.as_bytes());
        }
        let tree = whole(&kept);
        let ids: Vec<u64> =
            tree["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [1, 6]);
        assert_eq!(kept.bytes, kept.nodes.values().map(|node| node.size).sum::<usize>());
    }

    #[test]
    fn a_piece_is_said_to_fit_only_while_the_update_has_room_and_none_was_dropped() {
        let mut kept = Kept::default();
        assert!(kept.fits(KEPT_MOST));
        kept.piece(&[b' '; 10]);
        assert!(!kept.fits(KEPT_MOST - 9));
        assert!(kept.fits(KEPT_MOST - 10));
        kept.piece(&vec![b' '; KEPT_MOST]);
        // The update was dropped: nothing more of it fits.
        assert!(!kept.fits(1));
        kept.last(b"");
        assert!(kept.fits(KEPT_MOST));
    }

    #[test]
    fn a_lost_piece_loses_the_tree_and_the_rest_of_its_update() {
        let mut kept = kept(&[FIRST]);
        kept.lose(false);
        assert_eq!(kept.whole(), None);
        // The rest of that update is dropped, however it reads.
        kept.last(FIRST.as_bytes());
        assert_eq!(kept.whole(), None);
        kept.last(FIRST.as_bytes());
        assert!(kept.whole().is_some());
        kept.lose(true);
        assert_eq!(kept.whole(), None);
        kept.last(FIRST.as_bytes());
        assert!(kept.whole().is_some());
    }

    #[test]
    fn a_cleared_tree_is_none() {
        let mut kept = kept(&[FIRST]);
        kept.clear();
        assert_eq!(kept.whole(), None);
    }
}
