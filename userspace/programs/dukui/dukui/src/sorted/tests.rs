// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::Cell;
use std::cmp::Ordering;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::Sorted;
use super::order::Order;

/// The sort key of an item whose key is its number: the order is the
/// numbers'.
fn by_number() -> impl Fn(&u32) -> Option<u32> {
    |key| Some(*key)
}

fn sorted_of(keys: &[u32]) -> Sorted<u32, u32> {
    let mut sorted = Sorted::new();
    sorted.rebuild(keys, by_number());
    sorted
}

#[test]
fn a_new_list_is_empty() {
    let sorted = Sorted::<u32, u32>::new();
    assert!(sorted.is_empty());
    assert_eq!(sorted.len(), 0);
    assert!(sorted.keys().is_empty());
    assert_eq!(sorted.get(0), None);
    assert!(sorted.sections().is_empty());
}

#[test]
fn a_rebuild_orders_the_keys_by_their_sort_keys_and_drops_those_without_one() {
    let mut sorted = Sorted::<u32, i64>::new();
    sorted.rebuild([5, 3, 9, 4], |key| (*key != 4).then_some(-i64::from(*key)));
    assert_eq!(sorted.keys().to_vec(), [9, 5, 3]);
    assert_eq!(sorted.len(), 3);
    assert_eq!(sorted.get(1), Some(&5));
    assert_eq!(sorted.position(&3), Some(2));
    assert_eq!(sorted.position(&4), None);
}

#[test]
fn a_key_given_twice_to_a_rebuild_is_placed_once() {
    let sorted = sorted_of(&[2, 1, 2, 1]);
    assert_eq!(sorted.keys().to_vec(), [1, 2]);
    assert_eq!(sorted.sections(), [((), 2)]);
}

#[test]
fn a_rebuild_replaces_what_the_list_held() {
    let mut sorted = sorted_of(&[1, 2, 3]);
    sorted.rebuild(vec![7, 6], by_number());
    assert_eq!(sorted.keys().to_vec(), [6, 7]);
    assert_eq!(sorted.position(&1), None);
}

#[test]
fn an_update_moves_adds_and_removes_the_keys_it_names() {
    let mut sorted = sorted_of(&[10, 20, 30, 40]);
    let sort_key = |key: &u32| match key {
        10 => Some(35),
        20 => None,
        50 => Some(5),
        other => Some(*other),
    };
    sorted.update([10, 20, 50], sort_key);
    assert_eq!(sorted.keys().to_vec(), [50, 30, 10, 40]);
    assert_eq!(sorted.position(&10), Some(2));
    assert_eq!(sorted.position(&20), None);
}

#[test]
fn an_update_takes_the_keys_of_a_list_by_value_or_by_reference() {
    let mut sorted = sorted_of(&[1, 2, 3]);
    let touched = crate::Keys::from([2_u32, 9]);
    sorted.update(&touched, |key| Some(*key + 100));
    assert_eq!(sorted.keys().to_vec(), [1, 3, 2, 9]);
    sorted.update(touched, |key| Some(*key));
    assert_eq!(sorted.keys().to_vec(), [1, 2, 3, 9]);
}

#[test]
fn an_update_that_changes_nothing_leaves_the_list_shared() {
    let mut sorted = sorted_of(&[1, 2, 3]);
    let before = sorted.keys();
    sorted.update([2, 40], |key| (*key != 40).then_some(*key));
    assert!(sorted.keys().same_list(&before));
}

#[test]
fn an_update_changes_only_the_chunk_a_key_moves_in_and_out_of() {
    let all: Vec<u32> = (0..100_000).map(|n| n * 2).collect();
    let mut sorted = sorted_of(&all);
    let before = sorted.keys();
    sorted.update([100_000], |_| Some(50_001));
    let now = sorted.keys();
    assert_eq!(now.len(), before.len());
    let changed: Vec<Range<usize>> = now.changes_since(&before).expect("one family");
    let named: usize = changed.iter().map(Range::len).sum();
    assert!(changed.iter().any(|range| range.contains(&25_001)), "{changed:?}");
    assert!((1..=200).contains(&named), "{named} positions named");
    assert_eq!(sorted.position(&100_000), Some(25_001));
}

#[test]
fn a_rebuild_leaves_nothing_in_common_with_the_list_before() {
    let mut sorted = sorted_of(&[1, 2, 3]);
    let before = sorted.keys();
    sorted.rebuild([1, 2, 3], by_number());
    assert_eq!(sorted.keys().changes_since(&before), None);
}

#[test]
fn a_list_without_sections_is_one_section_of_every_key() {
    let mut sorted = sorted_of(&[4, 8]);
    assert_eq!(sorted.sections(), [((), 2)]);
    sorted.update([4, 8], |_| None);
    assert!(sorted.sections().is_empty());
}

/// Items numbered 0 to 99 by hundreds: the section of a sort key is its
/// hundred.
fn by_hundreds() -> Sorted<u32, u32, u32> {
    Sorted::with_sections(|sort_key| sort_key / 100)
}

#[test]
fn sections_count_their_keys_in_the_order_of_the_keys() {
    let mut sorted = by_hundreds();
    sorted.rebuild([250, 5, 120, 101, 7, 299], by_number());
    assert_eq!(sorted.sections(), [(0, 2), (1, 2), (2, 2)]);
    assert_eq!(sorted.keys().to_vec(), [5, 7, 101, 120, 250, 299]);
}

#[test]
fn an_update_keeps_the_counts_of_the_sections_it_moves_keys_between() {
    let mut sorted = by_hundreds();
    sorted.rebuild([5, 7, 101, 250], by_number());
    sorted.update([7, 250], |key| Some(if *key == 7 { 150 } else { 260 }));
    assert_eq!(sorted.sections(), [(0, 1), (1, 2), (2, 1)]);
    assert_eq!(sorted.keys().to_vec(), [5, 101, 7, 250]);
}

#[test]
fn a_section_appears_between_two_others_and_goes_with_its_last_key() {
    let mut sorted = by_hundreds();
    sorted.rebuild([5, 250], by_number());
    sorted.update([120], |key| Some(*key));
    assert_eq!(sorted.sections(), [(0, 1), (1, 1), (2, 1)]);
    sorted.update([120], |_| None);
    assert_eq!(sorted.sections(), [(0, 1), (2, 1)]);
    sorted.update([5], |_| Some(900));
    assert_eq!(sorted.sections(), [(2, 1), (9, 1)]);
}

#[test]
fn a_section_that_starts_before_every_other_goes_first() {
    let mut sorted = by_hundreds();
    sorted.rebuild([150], by_number());
    sorted.update([3], |key| Some(*key));
    assert_eq!(sorted.sections(), [(0, 1), (1, 1)]);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "does not keep each section's keys together")]
fn a_rebuild_whose_order_splits_a_section_is_refused_by_a_debug_build() {
    let mut sorted = Sorted::<u32, u32, u32>::with_sections(|sort_key| sort_key % 2);
    sorted.rebuild([1, 2, 3], by_number());
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "does not keep each section's keys together")]
fn an_update_that_puts_a_new_section_inside_another_is_refused_by_a_debug_build() {
    let mut sorted = Sorted::<u32, u32, u32>::with_sections(|sort_key| sort_key % 2);
    sorted.rebuild([2, 4], by_number());
    sorted.update([3], by_number());
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "does not keep each section's keys together")]
fn an_update_that_puts_a_key_away_from_its_section_is_refused_by_a_debug_build() {
    let mut sorted = Sorted::<u32, u32, u32>::with_sections(|sort_key| sort_key / 10 % 2);
    sorted.rebuild([1, 11], by_number());
    sorted.update([22], by_number());
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "two keys have the same sort key")]
fn two_keys_with_one_sort_key_are_refused_by_a_debug_build() {
    let mut sorted = Sorted::<u32, u32>::new();
    sorted.rebuild([1, 2], |_| Some(0));
}

thread_local! {
    static COMPARISONS: Cell<u64> = const { Cell::new(0) };
}

/// A sort key that counts how often it is compared.
#[derive(Clone, PartialEq, Eq)]
struct Counted(u32);

impl PartialOrd for Counted {
    fn partial_cmp(&self, other: &Counted) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Counted {
    fn cmp(&self, other: &Counted) -> Ordering {
        COMPARISONS.set(COMPARISONS.get() + 1);
        self.0.cmp(&other.0)
    }
}

#[test]
fn a_single_update_of_a_million_keys_compares_a_few_dozen_sort_keys_and_changes_a_few_chunks() {
    const KEYS: u32 = 1_000_000;
    let mut sorted = Sorted::<u32, Counted>::new();
    sorted.rebuild(0..KEYS, |key| Some(Counted(key * 2)));
    let rebuild_comparisons = COMPARISONS.replace(0);
    assert!(rebuild_comparisons > u64::from(KEYS), "{rebuild_comparisons} comparisons to rebuild");
    let before = sorted.keys();

    sorted.update([700_000], |_| Some(Counted(3)));
    let moved_comparisons = COMPARISONS.replace(0);
    assert!(moved_comparisons <= 100, "{moved_comparisons} comparisons to move one key");
    assert_eq!(sorted.position(&700_000), Some(2));
    COMPARISONS.set(0);
    sorted.update([KEYS + 5], |_| Some(Counted(KEYS * 2 + 1)));
    sorted.update([KEYS + 5], |_| None);
    assert!(COMPARISONS.replace(0) <= 200);

    let changed = sorted.keys().changes_since(&before).expect("one family");
    let named: usize = changed.iter().map(Range::len).sum();
    assert!(named <= 4 * 64, "{named} positions named for one move");
}

#[test]
#[should_panic(expected = "the same sort key")]
fn two_items_with_one_sort_key_are_the_app_s_bug() {
    let mut sorted = sorted_of(&[1, 2]);
    sorted.update([3], |_| Some(2));
}

#[test]
fn an_item_that_shares_its_sort_key_leaves_the_order_as_itself() {
    let mut sorted = sorted_of(&[1, 2]);
    // A debug build reports the tie, and a release build goes on: the
    // order stays whole either way.
    let tie = catch_unwind(AssertUnwindSafe(|| sorted.update([3], |_| Some(2))));
    assert!(tie.is_err());
    sorted.update([2], |_| None);
    assert_eq!(sorted.keys().to_vec(), [1, 3]);
    sorted.update([3], |_| None);
    assert_eq!(sorted.keys().to_vec(), [1]);
}

/// The sort key of a number in the order that has the highest first.
fn turned(key: u32) -> i64 {
    -i64::from(key)
}

#[test]
fn an_order_that_another_follows_takes_keys_with_the_other_s_sort_keys() {
    let section = |_: &i64| ();
    let mut order =
        Order::build((1..=9).filter(|key| *key != 5), &|key| Some(i64::from(*key)), &section);
    order.follow(&5, Some(turned(5)), &section);
    order.follow(&2, Some(turned(2)), &section);
    assert_eq!(order.keys.to_vec(), [1, 2, 3, 4, 6, 7, 8, 9, 5]);
    for left in [9, 5, 1, 2, 8, 3, 4, 7, 6] {
        assert_eq!(order.keys.iter().position(|key| *key == left), order.position(&left));
        order.follow(&left, None, &section);
        assert_eq!(order.position(&left), None);
    }
    assert!(order.sections.is_empty());
}

#[test]
fn what_is_new_to_an_order_that_another_follows_joins_its_section() {
    let section = |sort_key: &(u8, u32)| sort_key.0;
    let mut order = Order::build(
        vec![10, 11, 20, 21].into_iter(),
        &|key| Some(((*key / 10) as u8, *key)),
        &section,
    );
    order.follow(&12, Some((1, 0)), &section);
    order.follow(&30, Some((3, 0)), &section);
    assert_eq!(order.keys.to_vec(), [10, 11, 12, 20, 21, 30]);
    assert_eq!(order.sections, [(1, 3), (2, 2), (3, 1)]);
}
