// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Matching a view's elements to the last view's, so the state widgets keep
//! (hover, focus, a cursor, a scroll position) stays where the person left
//! it (section 8.7 of the design).
//!
//! Each new node takes the place of the last view's node with its key, or,
//! unkeyed, the one at the same place among the siblings of its kind. A
//! matched node keeps its widget's state; a value control whose target
//! changed starts fresh, as does every node that matched none.

use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use crate::element::{Kind, Node};
use crate::ids::InstanceId;
use crate::key::ElementKey;
use crate::log;

/// A widget as the last view left it.
#[derive(Debug)]
pub(crate) struct Retained {
    identity: Identity,
    key: Option<ElementKey>,
    target: Option<u64>,
    /// The widget's own state, which its kind makes on first use.
    pub(crate) state: Option<Box<dyn Any>>,
    pub(crate) children: Vec<Retained>,
}

/// What a node must be to take an old node's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Identity {
    Empty,
    Widget(TypeId),
    Part(InstanceId),
}

fn identity(node: &Node) -> Identity {
    match &node.kind {
        Kind::Empty => Identity::Empty,
        Kind::Widget(widget) => Identity::Widget((**widget).type_id()),
        Kind::Part(part) => Identity::Part(part.id),
    }
}

fn target(node: &Node) -> Option<u64> {
    match &node.kind {
        Kind::Widget(widget) => widget.target(),
        Kind::Empty | Kind::Part(_) => None,
    }
}

/// The widgets of the view whose root is `root`, matched to `last`, the
/// last view's. `owner` names the component in a debug build's warnings.
pub(crate) fn reconcile(last: Option<Retained>, root: &Rc<Node>, owner: &str) -> Retained {
    let last = last.filter(|last| last.identity == identity(root) && last.key == root.key);
    one(last, root, owner)
}

fn one(last: Option<Retained>, node: &Node, owner: &str) -> Retained {
    let target = target(node);
    let (state, last_children) = match last {
        Some(last) if last.target == target => (last.state, Some(last.children)),
        // A value control acting on another target starts fresh, children
        // and all: they belong to the old target too.
        Some(_) | None => (None, None),
    };
    Retained {
        identity: identity(node),
        key: node.key.clone(),
        target,
        state,
        children: children(last_children, node, owner),
    }
}

/// The children of `node` matched to `last`, the children of the same node
/// in the last view, or `None` when the node is new or starts fresh.
fn children(last: Option<Vec<Retained>>, node: &Node, owner: &str) -> Vec<Retained> {
    let new = &node.children;
    // A first view of a list has no earlier count to differ from.
    if let Some(last) = &last
        && node.from_iterator
        && last.len() != new.len()
        && new.iter().any(|child| child.key.is_none())
    {
        log::debug(format_args!(
            "{owner}: the {} rows of a {} made from an iterator have no keys, and their number changed \
             from {} to {}; key each with `.key(..)`",
            new.len(),
            node.kind.name(),
            last.len(),
            new.len()
        ));
    }
    let last = last.unwrap_or_default();
    let duplicated = duplicated_keys(new);
    let mut keyed: HashMap<(Identity, ElementKey), usize> = HashMap::new();
    let mut unkeyed: HashMap<Identity, VecDeque<usize>> = HashMap::new();
    for (place, retained) in last.iter().enumerate() {
        match &retained.key {
            Some(key) => {
                keyed.entry((retained.identity, key.clone())).or_insert(place);
            }
            None => unkeyed.entry(retained.identity).or_default().push_back(place),
        }
    }
    let mut last: Vec<Option<Retained>> = last.into_iter().map(Some).collect();
    new.iter()
        .map(|child| {
            let identity = identity(child);
            let place = match &child.key {
                Some(key) => {
                    let place = keyed.remove(&(identity, key.clone()));
                    if place.is_none() && duplicated.contains(key) {
                        log::debug(format_args!("{owner}: two siblings have the key {key:?}"));
                    }
                    place
                }
                None => unkeyed.get_mut(&identity).and_then(VecDeque::pop_front),
            };
            one(place.and_then(|place| last[place].take()), child, owner)
        })
        .collect()
}

/// The keys that more than one of `nodes` has. Only a debug build's warning
/// reads them, so a release build skips the scan.
fn duplicated_keys(nodes: &[Rc<Node>]) -> HashSet<&ElementKey> {
    let mut duplicated = HashSet::new();
    if cfg!(debug_assertions) {
        let mut seen = HashSet::new();
        for key in nodes.iter().filter_map(|node| node.key.as_ref()) {
            if !seen.insert(key) {
                duplicated.insert(key);
            }
        }
    }
    duplicated
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::{Retained, reconcile};
    use crate::element::test_kind::{boxed, field, listed};
    use crate::element::{Element, IntoElement, Node};
    use crate::log;
    use crate::rng::Rng;

    type E = Element<()>;

    fn root(children: Vec<E>) -> Rc<Node> {
        listed("list", children).node
    }

    /// Gives each retained node a state of `value`.
    fn stamp(retained: &mut Retained, value: u64) {
        retained.state = Some(Box::new(value));
    }

    fn state(retained: &Retained) -> Option<u64> {
        retained.state.as_ref().and_then(|state| state.downcast_ref::<u64>()).copied()
    }

    #[test]
    fn keyed_rows_keep_their_state_when_they_move() {
        let view = |keys: &[u64]| {
            root(keys.iter().map(|key| boxed::<()>("row", vec![]).key(*key)).collect())
        };
        let mut retained = reconcile(None, &view(&[1, 2, 3]), "List");
        for row in &mut retained.children {
            let key = format!("{:?}", row.key.as_ref().unwrap()).parse().unwrap();
            stamp(row, key);
        }
        let moved = reconcile(Some(retained), &view(&[3, 1, 4]), "List");
        let states: Vec<Option<u64>> = moved.children.iter().map(state).collect();
        assert_eq!(states, [Some(3), Some(1), None]);
    }

    #[test]
    fn unkeyed_siblings_match_by_place_among_their_kind() {
        let first = root(vec![boxed("a", vec![]), field(7), boxed("a", vec![])]);
        let mut retained = reconcile(None, &first, "Form");
        stamp(&mut retained.children[0], 1);
        stamp(&mut retained.children[1], 2);
        stamp(&mut retained.children[2], 3);
        // A field gone from between the boxes leaves each box its own.
        let second = root(vec![boxed("a", vec![]), boxed("a", vec![])]);
        let retained = reconcile(Some(retained), &second, "Form");
        let states: Vec<Option<u64>> = retained.children.iter().map(state).collect();
        assert_eq!(states, [Some(1), Some(3)]);
        let _ = log::take();
    }

    #[test]
    fn a_value_control_with_another_target_starts_fresh() {
        let mut retained = reconcile(None, &root(vec![field(1)]), "Editor");
        stamp(&mut retained.children[0], 9);
        let same = reconcile(Some(retained), &root(vec![field(1)]), "Editor");
        assert_eq!(state(&same.children[0]), Some(9));
        let other = reconcile(Some(same), &root(vec![field(2)]), "Editor");
        assert_eq!(state(&other.children[0]), None);
        let _ = log::take();
    }

    #[test]
    fn unkeyed_rows_from_an_iterator_that_change_in_number_are_warned_of() {
        let _ = log::take();
        let retained = reconcile(None, &root(vec![boxed("row", vec![])]), "List");
        assert_eq!(log::take(), Vec::<String>::new(), "a first show has no count to differ from");
        let _ = reconcile(
            Some(retained),
            &root(vec![boxed("row", vec![]), boxed("row", vec![])]),
            "List",
        );
        let lines = log::take();
        assert!(lines.iter().any(|line| line.contains("have no keys")), "{lines:?}");
    }

    #[test]
    fn a_first_show_of_an_unkeyed_list_from_an_iterator_logs_nothing() {
        let _ = log::take();
        let rows = || root(vec![boxed("row", vec![]), boxed("row", vec![])]);
        let retained = reconcile(None, &rows(), "List");
        assert_eq!(log::take(), Vec::<String>::new());
        // The same count in a retained list is no change either.
        let _ = reconcile(Some(retained), &rows(), "List");
        assert_eq!(log::take(), Vec::<String>::new());
    }

    /// A random tree of keyed boxes, each keyed by a number unique in the
    /// whole tree, so its state can be checked wherever it moves.
    fn random_tree(rng: &mut Rng, next_key: &mut u64) -> Vec<(u64, Vec<u64>)> {
        let rows = rng.next_u64() % 6;
        (0..rows)
            .map(|_| {
                *next_key += 1;
                let key = *next_key;
                let children = (0..rng.next_u64() % 3)
                    .map(|_| {
                        *next_key += 1;
                        *next_key
                    })
                    .collect();
                (key, children)
            })
            .collect()
    }

    fn build(tree: &[(u64, Vec<u64>)]) -> Rc<Node> {
        root(
            tree.iter()
                .map(|(key, children)| {
                    let children = children
                        .iter()
                        .map(|child| boxed::<()>("cell", vec![]).key(*child))
                        .collect();
                    listed("row", children).key(*key)
                })
                .collect(),
        )
    }

    fn stamp_all(retained: &mut Retained) {
        if let Some(key) = &retained.key {
            let key: u64 = format!("{key:?}").parse().unwrap();
            stamp(retained, key);
        }
        retained.children.iter_mut().for_each(stamp_all);
    }

    fn check_all(retained: &Retained, kept: &[u64]) {
        if let Some(key) = &retained.key {
            let key: u64 = format!("{key:?}").parse().unwrap();
            let expected = kept.contains(&key).then_some(key);
            assert_eq!(state(retained), expected, "key {key}");
        }
        retained.children.iter().for_each(|child| check_all(child, kept));
    }

    #[test]
    fn keyed_widgets_keep_their_state_through_random_changes() {
        let mut rng = Rng::seeded(461);
        for _ in 0..200 {
            let mut next_key = 0;
            let mut tree = random_tree(&mut rng, &mut next_key);
            let mut retained = reconcile(None, &build(&tree), "Random");
            stamp_all(&mut retained);
            let before: Vec<u64> = tree
                .iter()
                .flat_map(|(key, children)| [*key].into_iter().chain(children.iter().copied()))
                .collect();
            // Shuffle the rows, drop some, add new ones, shuffle cells.
            for place in (1..tree.len()).rev() {
                tree.swap(place, (rng.next_u64() % (place as u64 + 1)) as usize);
            }
            tree.retain(|_| !rng.next_u64().is_multiple_of(4));
            tree.extend(random_tree(&mut rng, &mut next_key));
            for (_, children) in &mut tree {
                children.reverse();
            }
            let retained = reconcile(Some(retained), &build(&tree), "Random");
            check_all(&retained, &before);
        }
        let _ = log::take();
    }
}
