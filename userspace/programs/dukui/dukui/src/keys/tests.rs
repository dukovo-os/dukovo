// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::ops::Range;

use super::Keys;
use super::node::{BRANCH_MAX, BRANCH_MIN, LEAF_MAX, LEAF_MIN, Node};
use crate::rng::Rng;

/// A list of `0..count`, which takes `count / LEAF_MAX` leaves or more.
fn counting(count: u32) -> Keys<u32> {
    (0..count).collect()
}

/// Checks the shape the tree promises: every length and first key a
/// branch keeps is right, every leaf is at one depth, and every node but
/// the root holds at least its minimum.
fn assert_well_formed(keys: &Keys<u32>) {
    fn walk(node: &Node<u32>, is_root: bool, depth: usize, leaf_depths: &mut HashSet<usize>) {
        match node {
            Node::Leaf(held) => {
                assert!(held.len() <= LEAF_MAX);
                assert!(is_root || held.len() >= LEAF_MIN, "a leaf of {} keys", held.len());
                leaf_depths.insert(depth);
            }
            Node::Branch(children) => {
                assert!(children.len() <= BRANCH_MAX);
                assert!(
                    children.len() >= if is_root { 2 } else { BRANCH_MIN },
                    "a branch of {} children",
                    children.len()
                );
                for child in children {
                    assert_eq!(child.len, child.node.len());
                    assert_eq!(Some(&child.first), Some(child.node.get(0)));
                    walk(&child.node, false, depth + 1, leaf_depths);
                }
            }
        }
    }
    let mut leaf_depths = HashSet::new();
    walk(&keys.root, true, 0, &mut leaf_depths);
    assert_eq!(leaf_depths.len(), 1, "leaves at depths {leaf_depths:?}");
    assert_eq!(keys.root.len(), keys.len());
}

/// Whether every position of `new` outside `ranges` holds a key `old` holds.
fn ranges_cover_what_is_new(new: &[u32], old: &[u32], ranges: &[Range<usize>]) -> bool {
    let old: HashSet<u32> = old.iter().copied().collect();
    new.iter()
        .enumerate()
        .all(|(position, key)| old.contains(key) || ranges.iter().any(|r| r.contains(&position)))
}

#[test]
fn a_clone_is_the_same_list() {
    let keys: Keys<u64> = (1..=3).collect();
    let clone = keys.clone();
    assert!(keys.same_list(&clone));
    assert_eq!(clone.to_vec(), [1, 2, 3]);
}

#[test]
fn different_lists_compare_by_their_keys() {
    let keys = Keys::from(vec![4_u64, 5]);
    let same = Keys::from([4_u64, 5]);
    assert!(!keys.same_list(&same));
    assert_eq!(keys, same);
    assert_ne!(keys, Keys::from([5_u64, 4]));
    assert_ne!(keys, Keys::from([4_u64]));
    assert_eq!(Keys::<u64>::new(), Keys::default());
    assert!(Keys::<u64>::new().is_empty());
}

#[test]
fn big_lists_compare_by_their_keys_too() {
    let (one, two) = (counting(5000), counting(5000));
    assert!(!one.same_list(&two));
    assert_eq!(one, two);
    let mut changed = one.clone();
    changed.insert(4000, 99_999);
    assert_ne!(one, changed);
    let mut other_end = one.clone();
    other_end.remove(4999);
    other_end.insert(4999, 77);
    assert_ne!(one, other_end);
}

#[test]
fn keys_read_by_position_and_print_as_a_list() {
    let keys = Keys::from([7_u64, 9]);
    assert_eq!(keys.first(), Some(&7));
    assert_eq!(keys.get(1), Some(&9));
    assert_eq!(keys.get(2), None);
    assert_eq!(keys.iter().sum::<u64>(), 16);
    assert_eq!(keys.len(), 2);
    assert_eq!(format!("{keys:?}"), "[7, 9]");
    assert_eq!(Keys::<u64>::new().first(), None);
}

#[test]
fn a_list_of_many_keys_reads_back_in_order_at_every_position() {
    for count in [0, 1, 63, 64, 65, 1000, 1024, 1025, 70_000] {
        let keys = counting(count);
        assert_well_formed(&keys);
        assert_eq!(keys.len(), count as usize);
        assert!(keys.iter().copied().eq(0..count), "{count} keys in order");
        assert_eq!(keys.iter().len(), count as usize);
        let step = (count as usize / 97).max(1);
        for position in (0..count as usize).step_by(step) {
            assert_eq!(keys.get(position), Some(&(position as u32)));
        }
    }
}

#[test]
fn equal_lists_hash_alike() {
    let state = RandomState::new();
    let (one, two) = (counting(3000), counting(3000));
    assert_eq!(state.hash_one(&one), state.hash_one(&two));
    assert_ne!(state.hash_one(&one), state.hash_one(counting(2999)));
}

#[test]
fn contains_finds_a_key_by_looking_at_each() {
    let keys = counting(500);
    assert!(keys.contains(&499));
    assert!(!keys.contains(&500));
}

#[test]
fn a_list_turns_into_an_iterator_of_its_keys() {
    let keys = Keys::from([3_u8, 1, 2]);
    assert_eq!((&keys).into_iter().copied().collect::<Vec<_>>(), [3, 1, 2]);
    assert_eq!(keys.into_iter().collect::<Vec<_>>(), [3, 1, 2]);
}

#[test]
fn inserts_and_removes_follow_a_vec_through_every_shape_of_tree() {
    let mut rng = Rng::seeded(11);
    for start in [0, 1, 64, 65, 500, 4100] {
        let mut model: Vec<u32> = (0..start).collect();
        let mut keys: Keys<u32> = model.iter().copied().collect();
        let mut next = start;
        for step in 0..6000 {
            // Grow while small, then shrink and grow again, so the tree
            // gains and loses levels.
            let grow = if step % 3000 < 2000 {
                !rng.next_u64().is_multiple_of(4)
            } else {
                rng.next_u64().is_multiple_of(4)
            };
            if grow || model.is_empty() {
                let at = (rng.next_u64() % (model.len() as u64 + 1)) as usize;
                model.insert(at, next);
                keys.insert(at, next);
                next += 1;
            } else {
                let at = (rng.next_u64() % model.len() as u64) as usize;
                assert_eq!(keys.remove(at), model.remove(at));
            }
            if step % 250 == 0 {
                assert_well_formed(&keys);
                assert_eq!(keys.to_vec(), model);
            }
        }
        assert_well_formed(&keys);
        assert_eq!(keys.to_vec(), model);
    }
}

#[test]
fn a_list_emptied_key_by_key_is_empty_and_well_formed() {
    let mut keys = counting(3000);
    for _ in 0..3000 {
        keys.remove(0);
    }
    assert!(keys.is_empty());
    assert_well_formed(&keys);
}

#[test]
fn a_change_leaves_the_clones_of_the_list_as_they_were() {
    let keys = counting(10_000);
    let mut changed = keys.clone();
    changed.insert(5000, 123_456);
    changed.remove(0);
    assert!(keys.iter().copied().eq(0..10_000));
    assert_eq!(changed.len(), 10_000);
    assert_eq!(changed.get(0), Some(&1));
    assert_eq!(changed.get(4999), Some(&123_456));
}

#[test]
#[should_panic(expected = "inserting at 4 in a list of 3")]
fn inserting_past_the_end_panics() {
    counting(3).insert(4, 0);
}

#[test]
#[should_panic(expected = "removing at 3 from a list of 3")]
fn removing_past_the_end_panics() {
    counting(3).remove(3);
}

#[test]
fn the_partition_point_is_found_like_a_slices() {
    for count in [0, 5, 64, 65, 2000, 70_000] {
        let keys: Keys<u32> = (0..count).map(|n| n * 2).collect();
        let sorted: Vec<u32> = keys.to_vec();
        for probe in [0, 1, 2, 3, count, (count * 2).saturating_sub(1), count * 2, count * 2 + 5] {
            assert_eq!(
                keys.partition_point(|key| *key < probe),
                sorted.partition_point(|key| *key < probe),
                "{count} keys, before {probe}"
            );
        }
    }
}

#[test]
fn lists_made_apart_have_no_changes_to_name() {
    assert_eq!(counting(100).changes_since(&counting(100)), None);
    assert_eq!(Keys::<u32>::new().changes_since(&Keys::new()), None);
}

#[test]
fn a_list_has_no_changes_since_itself_or_its_clone() {
    let keys = counting(5000);
    assert_eq!(keys.changes_since(&keys), Some(Vec::new()));
    assert_eq!(keys.changes_since(&keys.clone()), Some(Vec::new()));
}

#[test]
fn one_insert_names_the_piece_it_went_into() {
    let older = counting(100_000);
    let mut newer = older.clone();
    newer.insert(50_000, 999_999);
    let ranges = newer.changes_since(&older).expect("one family");
    assert_eq!(ranges.len(), 1);
    let range = &ranges[0];
    assert!(range.contains(&50_000));
    assert!(range.len() <= LEAF_MAX + 1, "{range:?}");
}

#[test]
fn one_removal_names_the_piece_it_left_and_the_older_list_names_the_key() {
    let older = counting(100_000);
    let mut newer = older.clone();
    assert_eq!(newer.remove(70_000), 70_000);
    let ranges = newer.changes_since(&older).expect("one family");
    assert!(ranges.iter().map(Range::len).sum::<usize>() <= LEAF_MAX + LEAF_MAX / 2);
    let back = older.changes_since(&newer).expect("one family");
    assert!(back.iter().any(|range| range.contains(&70_000)));
}

#[test]
fn a_move_names_both_ends_of_it() {
    let older = counting(100_000);
    let mut newer = older.clone();
    let key = newer.remove(10);
    newer.insert(90_000, key);
    let ranges = newer.changes_since(&older).expect("one family");
    assert!(ranges.iter().any(|range| range.contains(&90_000)));
    assert!(ranges.iter().any(|range| range.contains(&10)));
    assert!(ranges.iter().map(Range::len).sum::<usize>() <= 4 * LEAF_MAX);
}

#[test]
fn a_tree_that_gains_a_level_still_names_only_what_changed() {
    // A full tree: an insert splits a leaf, a branch and the root.
    let older = counting((LEAF_MAX * BRANCH_MAX * BRANCH_MAX) as u32);
    let mut newer = older.clone();
    newer.insert(8000, 999_999);
    assert_eq!(newer.root.height(), older.root.height() + 1);
    let ranges = newer.changes_since(&older).expect("one family");
    assert!(ranges_cover_what_is_new(&newer.to_vec(), &older.to_vec(), &ranges));
    assert!(ranges.iter().map(Range::len).sum::<usize>() <= LEAF_MAX + 1, "{ranges:?}");
    let back = older.changes_since(&newer).expect("one family");
    assert!(back.iter().map(Range::len).sum::<usize>() <= LEAF_MAX, "{back:?}");
}

#[test]
fn a_tree_that_loses_a_level_still_names_only_what_changed() {
    let mut older = counting((LEAF_MAX * BRANCH_MAX * BRANCH_MAX) as u32 + 1);
    let mut newer = older.clone();
    while newer.root.height() == older.root.height() {
        older = newer.clone();
        newer.remove(older.len() - 1);
    }
    let ranges = newer.changes_since(&older).expect("one family");
    assert!(ranges.iter().map(Range::len).sum::<usize>() <= 2 * LEAF_MAX, "{ranges:?}");
}

#[test]
fn the_ranges_cover_every_new_key_after_random_changes() {
    let mut rng = Rng::seeded(5);
    let older = counting(20_000);
    let mut newer = older.clone();
    let mut changes = 0_usize;
    for round in 0..40 {
        let at = (rng.next_u64() % newer.len() as u64) as usize;
        if rng.next_u64().is_multiple_of(2) {
            newer.insert(at, 100_000 + round);
        } else {
            newer.remove(at);
        }
        changes += 1;
        let ranges = newer.changes_since(&older).expect("one family");
        assert!(
            ranges_cover_what_is_new(&newer.to_vec(), &older.to_vec(), &ranges),
            "round {round}"
        );
        let named: usize = ranges.iter().map(Range::len).sum();
        assert!(
            named <= changes * (LEAF_MAX + LEAF_MAX / 2),
            "{named} positions for {changes} changes"
        );
    }
}

#[test]
fn a_small_list_names_all_its_keys_when_one_changes() {
    let older = counting(10);
    let mut newer = older.clone();
    newer.insert(3, 99);
    let ranges = newer.changes_since(&older).expect("one family");
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0], 0..11);
}
