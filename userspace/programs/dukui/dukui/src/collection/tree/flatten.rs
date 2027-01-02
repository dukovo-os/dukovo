// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree's visible items in order (section 13.3).
//!
//! The list under a tree shows one row for each item that is visible:
//! the roots, and the children of every visible item that is expanded.
//! Walking the tree gives them with what a row and the screen reader need:
//! how deep the item is, its place among its siblings, whether it is a
//! branch and whether it is expanded. The walk keeps its own stack, so a
//! tree a million levels deep cannot overflow the thread's.
//!
//! The walk asks `children` of the items that are expanded only, since
//! their children are rows and the list needs to count them. Whether a
//! collapsed item is a branch matters to its arrow, so it is asked when
//! the item's row is described (`row.rs`), which a list does for the rows
//! in and near view.

use std::collections::{HashMap, HashSet};
use std::fmt::Debug;
use std::hash::Hash;

use crate::Keys;
use crate::log;

use super::super::source::Items;
use super::children::TreeAnswer;

/// One visible item of a tree.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Node<K> {
    pub(super) key: K,
    /// How deep the item is, from 1 for a root.
    pub(super) level: usize,
    /// The item's place among its siblings, from 1.
    pub(super) position: usize,
    /// How many siblings the item has, itself included.
    pub(super) siblings: usize,
    /// Whether the item shows its children.
    pub(super) open: bool,
    /// What `children` said of the item, when the walk asked.
    pub(super) shape: Shape,
}

/// What `children` said of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// The walk did not ask: the item is collapsed.
    Unasked,
    /// The item has no children and no arrow.
    Leaf,
    /// The item is a branch.
    Holds(Contents),
}

impl Shape {
    /// What an answer of `children` says.
    pub(super) fn of<K>(answer: &TreeAnswer<'_, K>) -> Shape {
        match answer {
            TreeAnswer::Leaf => Shape::Leaf,
            TreeAnswer::Loading => Shape::Holds(Contents::Loading),
            TreeAnswer::Keys(kept) if count(kept) == 0 => Shape::Holds(Contents::Nothing),
            TreeAnswer::Keys(_) => Shape::Holds(Contents::Children),
        }
    }
}

/// An item that is not a leaf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Branch {
    pub(super) expanded: bool,
    pub(super) contents: Contents,
}

/// What a branch holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Contents {
    /// Children the app has not loaded yet.
    Loading,
    /// A folder with no children.
    Nothing,
    /// At least one child.
    Children,
}

impl<K: Hash + Eq> Node<K> {
    /// Whether the item is expanded and its children follow it.
    pub(super) fn is_open(&self) -> bool {
        self.open && matches!(self.shape, Shape::Holds(_))
    }

    /// What the item holds, if it is not a leaf. `asked` has the answers
    /// for the collapsed items whose rows were described; an item neither
    /// the walk nor a row asked about shows no arrow.
    pub(super) fn branch(&self, asked: &HashMap<K, Shape>) -> Option<Branch> {
        let shape = match self.shape {
            Shape::Unasked => asked.get(&self.key).copied().unwrap_or(Shape::Unasked),
            known => known,
        };
        match shape {
            Shape::Holds(contents) => Some(Branch { expanded: self.open, contents }),
            Shape::Unasked | Shape::Leaf => None,
        }
    }
}

/// The visible items of a tree.
pub(super) struct Flat<K> {
    pub(super) rows: Vec<Node<K>>,
    /// The expanded items still waiting for their children.
    pub(super) loading: HashSet<K>,
}

/// One level of the walk: a set of siblings and how far it has gone.
struct Level<'a, K> {
    siblings: Items<'a, K>,
    next: usize,
}

pub(super) fn count<K>(items: &Items<'_, K>) -> usize {
    match items {
        Items::Borrowed(keys) => keys.len(),
        Items::Shared(keys) => keys.len(),
    }
}

pub(super) fn nth<'a, 'b, K>(items: &'b Items<'a, K>, at: usize) -> Option<&'b K> {
    match items {
        Items::Borrowed(keys) => keys.get(at),
        Items::Shared(keys) => keys.get(at),
    }
}

/// The visible items under `roots`, where `children` answers for an item
/// and `expanded` says which items show their children. A key seen twice
/// is a bug in the app, as an item has one place in the tree: a debug
/// build panics naming it, and a release build shows its first place only.
pub(super) fn flatten<'a, K>(
    roots: Items<'a, K>,
    children: &dyn Fn(&K) -> TreeAnswer<'a, K>,
    expanded: &dyn Fn(&K) -> bool,
    owner: &str,
) -> Flat<K>
where
    K: Hash + Eq + Clone + Debug,
{
    let mut flat = Flat { rows: Vec::new(), loading: HashSet::new() };
    let mut seen: HashSet<K> = HashSet::new();
    let mut stack = vec![Level { siblings: roots, next: 0 }];
    while let Some(level) = stack.last_mut() {
        let Some(key) = nth(&level.siblings, level.next).cloned() else {
            stack.pop();
            continue;
        };
        level.next += 1;
        let (position, siblings) = (level.next, count(&level.siblings));
        let depth = stack.len();
        if !seen.insert(key.clone()) {
            log::bug(format_args!(
                "the tree in the view of {owner} shows the key {key:?} twice; an item shown in \
                 two places takes a key that says where it is, such as the pair of folder and \
                 file"
            ));
            continue;
        }
        let open = expanded(&key);
        let (shape, below) = if open {
            let answer = children(&key);
            let shape = Shape::of(&answer);
            if shape == Shape::Holds(Contents::Loading) {
                flat.loading.insert(key.clone());
            }
            match answer {
                TreeAnswer::Keys(kept) if shape == Shape::Holds(Contents::Children) => {
                    (shape, Some(kept))
                }
                _ => (shape, None),
            }
        } else {
            (Shape::Unasked, None)
        };
        flat.rows.push(Node { key, level: depth, position, siblings, open, shape });
        if let Some(kept) = below {
            stack.push(Level { siblings: kept, next: 0 });
        }
    }
    flat
}

/// Every item at or under `start` that is not a leaf, each once, in the
/// order a walk visits them: what `*` expands.
pub(super) fn branches_at_and_below<'a, K>(
    start: &K,
    children: &dyn Fn(&K) -> TreeAnswer<'a, K>,
) -> Vec<K>
where
    K: Hash + Eq + Clone,
{
    let mut found = Vec::new();
    let mut seen: HashSet<K> = HashSet::new();
    let mut pending = vec![start.clone()];
    while let Some(key) = pending.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        match children(&key) {
            TreeAnswer::Leaf => {}
            TreeAnswer::Loading => found.push(key),
            TreeAnswer::Keys(kept) => {
                found.push(key);
                // Pushed last to first, so the first child is walked next.
                pending.extend((0..count(&kept)).rev().filter_map(|at| nth(&kept, at).cloned()));
            }
        }
    }
    found
}

/// The index of the item `index` hangs from: the nearest row above it
/// that is less deep.
pub(super) fn parent<K>(rows: &Keys<Node<K>>, index: usize) -> Option<usize> {
    let level = rows.get(index)?.level;
    (0..index).rev().find(|above| rows.get(*above).is_some_and(|row| row.level < level))
}

/// The index after the last row under the item `index`: where the next
/// row that is not one of its descendants stands.
pub(super) fn end_of_subtree<K>(rows: &Keys<Node<K>>, index: usize) -> usize {
    let Some(level) = rows.get(index).map(|row| row.level) else { return index };
    (index + 1..rows.len())
        .find(|below| rows.get(*below).is_some_and(|row| row.level <= level))
        .unwrap_or(rows.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree of numbers: 1 (2 (4, 5), 3 (loading)), 6 (an empty folder),
    /// 7 (a leaf).
    #[allow(clippy::trivially_copy_pass_by_ref)] // A children function takes the key by reference.
    fn answer(key: &i32) -> TreeAnswer<'static, i32> {
        let keys = |keys: Vec<i32>| TreeAnswer::Keys(Items::Shared(Keys::from(keys)));
        match key {
            1 => keys(vec![2, 3]),
            2 => keys(vec![4, 5]),
            3 => TreeAnswer::Loading,
            6 => keys(Vec::new()),
            _ => TreeAnswer::Leaf,
        }
    }

    fn walk(open: &[i32]) -> Flat<i32> {
        let roots = Items::Shared(Keys::from(vec![1, 6, 7]));
        flatten(roots, &answer, &|key| open.contains(key), "Files")
    }

    fn shape(flat: &Flat<i32>) -> Vec<(i32, usize)> {
        flat.rows.iter().map(|row| (row.key, row.level)).collect()
    }

    #[test]
    fn collapsed_roots_are_the_only_rows() {
        assert_eq!(shape(&walk(&[])), [(1, 1), (6, 1), (7, 1)]);
    }

    #[test]
    fn an_expanded_item_is_followed_by_its_children_one_level_deeper() {
        assert_eq!(shape(&walk(&[1, 2])), [(1, 1), (2, 2), (4, 3), (5, 3), (3, 2), (6, 1), (7, 1)]);
    }

    #[test]
    fn the_children_of_a_collapsed_item_stay_hidden_whatever_they_are_set_to() {
        assert_eq!(shape(&walk(&[2])), [(1, 1), (6, 1), (7, 1)]);
    }

    #[test]
    fn each_item_knows_its_place_among_its_siblings() {
        let flat = walk(&[1, 2]);
        let places: HashMap<i32, (usize, usize)> =
            flat.rows.iter().map(|row| (row.key, (row.position, row.siblings))).collect();
        assert_eq!(places[&1], (1, 3));
        assert_eq!(places[&7], (3, 3));
        assert_eq!(places[&3], (2, 2));
        assert_eq!(places[&5], (2, 2));
    }

    #[test]
    fn an_expanded_item_says_what_it_holds_and_a_collapsed_one_is_not_asked() {
        let flat = walk(&[1, 3, 6, 7]);
        let shape = |key: i32| flat.rows.iter().find(|row| row.key == key).unwrap().shape;
        assert_eq!(shape(7), Shape::Leaf);
        assert_eq!(shape(1), Shape::Holds(Contents::Children));
        assert_eq!(shape(3), Shape::Holds(Contents::Loading));
        assert_eq!(shape(6), Shape::Holds(Contents::Nothing));
        assert_eq!(shape(2), Shape::Unasked);
    }

    #[test]
    fn a_branch_is_what_the_walk_or_a_row_asked() {
        let flat = walk(&[1]);
        let reports = |key: i32, asked: &HashMap<i32, Shape>| {
            flat.rows.iter().find(|row| row.key == key).unwrap().branch(asked)
        };
        let (children, nothing) = (Contents::Children, HashMap::new());
        assert_eq!(reports(1, &nothing), Some(Branch { expanded: true, contents: children }));
        assert_eq!(reports(2, &nothing), None, "no one asked about Reports");
        let asked = HashMap::from([(2, Shape::Holds(children)), (7, Shape::Leaf)]);
        assert_eq!(reports(2, &asked), Some(Branch { expanded: false, contents: children }));
        assert_eq!(reports(7, &asked), None);
    }

    #[test]
    fn the_walk_asks_for_the_children_of_expanded_items_only() {
        let asked = std::cell::RefCell::new(Vec::new());
        let counting = |key: &i32| {
            asked.borrow_mut().push(*key);
            answer(key)
        };
        let roots = Items::Shared(Keys::from(vec![1, 6, 7]));
        flatten(roots, &counting, &|key| [1, 2].contains(key), "Files");
        assert_eq!(*asked.borrow(), [1, 2]);
    }

    #[test]
    fn an_expanded_item_that_is_loading_is_listed_as_waiting() {
        assert!(walk(&[1]).loading.is_empty(), "collapsed, it asks for nothing");
        assert_eq!(walk(&[1, 3]).loading, HashSet::from([3]));
        assert!(walk(&[3]).loading.is_empty(), "an item of a collapsed folder is not in view");
    }

    #[test]
    #[should_panic(expected = "shows the key 4 twice")]
    fn a_key_seen_twice_panics_naming_it_in_a_debug_build() {
        let twice = |key: &i32| match key {
            1 => TreeAnswer::Keys(Items::Shared(Keys::from(vec![4]))),
            _ => TreeAnswer::Leaf,
        };
        let roots = Items::Shared(Keys::from(vec![1, 4]));
        flatten(roots, &twice, &|_| true, "Files");
    }

    #[test]
    fn a_tree_a_hundred_thousand_levels_deep_walks_without_overflowing_the_stack() {
        let chain = |key: &u32| {
            if *key < 100_000 {
                TreeAnswer::Keys(Items::Shared(Keys::from(vec![key + 1])))
            } else {
                TreeAnswer::Leaf
            }
        };
        let flat = flatten(Items::Shared(Keys::from(vec![0u32])), &chain, &|_| true, "Files");
        assert_eq!(flat.rows.len(), 100_001);
        assert_eq!(flat.rows[100_000].level, 100_001);
    }

    #[test]
    fn star_finds_every_branch_at_and_below_an_item_once_in_walk_order() {
        assert_eq!(branches_at_and_below(&1, &answer), [1, 2, 3]);
        assert_eq!(branches_at_and_below(&7, &answer), Vec::<i32>::new());
        assert_eq!(branches_at_and_below(&6, &answer), [6]);
    }

    #[test]
    fn star_stops_at_an_item_that_is_its_own_descendant() {
        let circle = |key: &i32| TreeAnswer::Keys(Items::Shared(Keys::from(vec![(key + 1) % 3])));
        assert_eq!(branches_at_and_below(&0, &circle), [0, 1, 2]);
    }

    #[test]
    fn the_parent_is_the_nearest_row_above_that_is_less_deep() {
        let rows: Keys<Node<i32>> = Keys::from(walk(&[1, 2]).rows);
        let parent_of = |key: i32| {
            let index = rows.iter().position(|row| row.key == key).unwrap();
            parent(&rows, index).map(|at| rows.get(at).unwrap().key)
        };
        assert_eq!(parent_of(1), None);
        assert_eq!(parent_of(5), Some(2));
        assert_eq!(parent_of(3), Some(1));
        assert_eq!(parent_of(6), None);
    }

    #[test]
    fn a_subtree_ends_where_the_next_row_is_not_deeper() {
        let rows: Keys<Node<i32>> = Keys::from(walk(&[1, 2]).rows);
        assert_eq!(end_of_subtree(&rows, 0), 5, "1 holds 2, 4, 5 and 3");
        assert_eq!(end_of_subtree(&rows, 1), 4, "2 holds 4 and 5");
        assert_eq!(end_of_subtree(&rows, 2), 3, "a leaf holds nothing");
        assert_eq!(end_of_subtree(&rows, 6), 7, "the last row ends the list");
    }
}
