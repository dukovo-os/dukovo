// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list's person has selected (section 13.1): the app's
//! [`Selection`], and the [`SelectionChange`] a list sends it.
//!
//! The list works out each change itself, from the platform's rules for
//! clicks and keys, and sends it as a command; `run` applies it with
//! [`Selection::apply`]. A change says what is selected after it, so
//! applying one costs as many keys as it selects: one row of a million
//! costs one row.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;
use std::sync::Arc;

use crate::Keys;

/// Holds the keys a person selected in a list, in the list's order, and the anchor that Shift
/// extends the selection from. `Selection::default()` is empty, as a new window's is.
///
/// It clones in constant time, so a view gives it to a list with
/// `.selection(&self.selection, ..)` at no cost however many rows are
/// selected.
pub struct Selection<K> {
    keys: Keys<K>,
    set: Arc<HashSet<K>>,
    anchor: Option<K>,
    /// The list's items as its last change saw them, which
    /// [`Selection::select_all`] selects.
    items: Keys<K>,
    /// Whether [`Selection::select_all`] asked for every item: the list
    /// selects those its last change did not see at its next read.
    all: bool,
}

/// Carries a change to a [`Selection`] in a list's command, for `run` to apply. It holds what is
/// selected after the change, and the anchor.
#[derive(Clone, PartialEq)]
pub struct SelectionChange<K> {
    keys: Keys<K>,
    anchor: Option<K>,
    items: Keys<K>,
}

impl<K: Hash + Eq + Clone> Selection<K> {
    /// The selected keys, in the list's order: shared, not copied, so a
    /// button, a menu and a context menu can each carry them.
    #[must_use]
    pub fn keys(&self) -> Keys<K> {
        self.keys.clone()
    }

    /// Whether `key` is selected.
    #[must_use]
    pub fn contains(&self, key: &K) -> bool {
        self.set.contains(key)
    }

    /// How many keys are selected.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The first selected key in the list's order.
    #[must_use]
    pub fn first(&self) -> Option<&K> {
        self.keys.first()
    }

    /// The selected key when exactly one is selected, for a menu or an
    /// editor that acts on one item.
    #[must_use]
    pub fn only(&self) -> Option<&K> {
        if self.keys.len() == 1 { self.keys.first() } else { None }
    }

    /// The key Shift extends the selection from.
    #[must_use]
    pub fn anchor(&self) -> Option<&K> {
        self.anchor.as_ref()
    }

    /// Applies a change the list sent.
    pub fn apply(&mut self, change: SelectionChange<K>) {
        self.set = Arc::new(change.keys.iter().cloned().collect());
        self.keys = change.keys;
        self.anchor = change.anchor;
        self.items = change.items;
        self.all = false;
    }

    /// Selects `key` alone, as a click does; it becomes the anchor.
    pub fn select(&mut self, key: K) {
        self.set = Arc::new(HashSet::from([key.clone()]));
        self.keys = Keys::from([key.clone()]);
        self.anchor = Some(key);
        self.all = false;
    }

    /// Selects `keys` alone, in the list's order as far as the list's last
    /// change showed it, as a window selects the notes an undo brought
    /// back. The anchor stays if it is among them.
    pub fn select_keys(&mut self, keys: impl IntoIterator<Item = K>) {
        let mut chosen: Vec<K> = Vec::new();
        let mut set = HashSet::new();
        for key in keys {
            if set.insert(key.clone()) {
                chosen.push(key);
            }
        }
        if !self.items.is_empty() {
            let at: HashMap<&K, usize> =
                self.items.iter().enumerate().map(|(index, key)| (key, index)).collect();
            chosen.sort_by_key(|key| at.get(key).copied().unwrap_or(usize::MAX));
        }
        self.anchor = self.anchor.take().filter(|anchor| set.contains(anchor));
        self.keys = Keys::from(chosen);
        self.set = Arc::new(set);
        self.all = false;
    }

    /// Selects every item of the list, as Ctrl+A does: at once the items
    /// the list's last change saw, and the rest, as items the app added
    /// since or every item of a selection no change reached yet, when the
    /// list next reads its items, before the frame shows.
    pub fn select_all(&mut self) {
        self.set = Arc::new(self.items.iter().cloned().collect());
        self.keys = self.items.clone();
        self.all = true;
    }

    /// Unselects `key`; the anchor goes with it.
    pub fn remove(&mut self, key: &K) {
        self.retain(|kept| kept != key);
    }

    /// Keeps selected only the keys `keep` is true for; the anchor stays
    /// if its key does.
    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        let kept: Vec<K> = self.keys.iter().filter(|key| keep(key)).cloned().collect();
        if kept.len() == self.keys.len() {
            return;
        }
        self.set = Arc::new(kept.iter().cloned().collect());
        self.anchor = self.anchor.take().filter(|anchor| self.set.contains(anchor));
        self.keys = Keys::from(kept);
        self.all = false;
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        self.keys = Keys::new();
        self.set = Arc::default();
        self.anchor = None;
        self.all = false;
    }

    /// The change that selects `keys`, in the order of `items`, with
    /// `anchor`, as a list sends it.
    pub(crate) fn change(keys: Keys<K>, anchor: Option<K>, items: Keys<K>) -> SelectionChange<K> {
        SelectionChange { keys, anchor, items }
    }

    /// The change that selects every one of the items `items` gives,
    /// where [`Selection::select_all`] asked for them and the selection
    /// has not seen them all: none when it has. `items` is called only
    /// then, as it may look at every item.
    pub(crate) fn all_of(&self, items: impl FnOnce() -> Keys<K>) -> Option<SelectionChange<K>> {
        if !self.all {
            return None;
        }
        let items = items();
        if self.items.same_list(&items) {
            return None;
        }
        Some(SelectionChange { keys: items.clone(), anchor: self.anchor.clone(), items })
    }

    /// The change that unselects the keys `lost`, which the items lost:
    /// the list sends it when its items change (section 13.1), and it
    /// costs as many keys as are selected, whatever `items` holds.
    pub(crate) fn without(&self, lost: &HashSet<K>, items: Keys<K>) -> SelectionChange<K> {
        let keys = self.keys.iter().filter(|key| !lost.contains(*key)).cloned().collect();
        let anchor = self.anchor.clone().filter(|anchor| !lost.contains(anchor));
        SelectionChange { keys, anchor, items }
    }
}

impl<K: Hash + Eq + Clone> SelectionChange<K> {
    /// The keys selected after it, in the list's order.
    #[must_use]
    pub fn keys(&self) -> &Keys<K> {
        &self.keys
    }

    /// The anchor after it.
    #[must_use]
    pub fn anchor(&self) -> Option<&K> {
        self.anchor.as_ref()
    }
}

impl<K> Default for Selection<K> {
    fn default() -> Selection<K> {
        Selection {
            keys: Keys::new(),
            set: Arc::new(HashSet::new()),
            anchor: None,
            items: Keys::new(),
            all: false,
        }
    }
}

impl<K> Clone for Selection<K>
where
    K: Clone,
{
    fn clone(&self) -> Selection<K> {
        Selection {
            keys: self.keys.clone(),
            set: Arc::clone(&self.set),
            anchor: self.anchor.clone(),
            items: self.items.clone(),
            all: self.all,
        }
    }
}

impl<K: PartialEq> PartialEq for Selection<K> {
    fn eq(&self, other: &Selection<K>) -> bool {
        self.keys == other.keys && self.anchor == other.anchor
    }
}

impl<K: fmt::Debug> fmt::Debug for Selection<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Selection")
            .field("keys", &self.keys)
            .field("anchor", &self.anchor)
            .finish_non_exhaustive()
    }
}

impl<K: fmt::Debug> fmt::Debug for SelectionChange<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectionChange")
            .field("keys", &self.keys)
            .field("anchor", &self.anchor)
            .finish_non_exhaustive()
    }
}

crate::recording::kept::own_record!(SelectionChange<K: crate::encoding::Value, Clone, Eq> {; value keys, anchor, items });

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Keys<u32> {
        (0..10).collect()
    }

    fn selected(selection: &Selection<u32>) -> Vec<u32> {
        selection.keys().iter().copied().collect()
    }

    #[test]
    fn a_new_selection_is_empty_and_a_change_says_what_is_selected_after_it() {
        let mut selection = Selection::default();
        assert!(selection.is_empty());
        assert_eq!(selection.only(), None);
        selection.apply(Selection::change([2, 5].into(), Some(2), items()));
        assert_eq!(selected(&selection), [2, 5]);
        assert!(selection.contains(&5) && !selection.contains(&3));
        assert_eq!(
            (selection.first(), selection.anchor(), selection.len()),
            (Some(&2), Some(&2), 2)
        );
        assert_eq!(selection.only(), None, "two are selected");
    }

    #[test]
    fn select_all_selects_the_items_the_last_change_saw_in_their_order() {
        let mut selection = Selection::default();
        selection.apply(Selection::change([4].into(), Some(4), items()));
        selection.select_all();
        assert_eq!(selected(&selection), (0..10).collect::<Vec<_>>());
        assert_eq!(selection.anchor(), Some(&4), "the anchor stays");
    }

    #[test]
    fn select_keys_orders_them_as_the_list_does_and_keeps_a_surviving_anchor() {
        let mut selection = Selection::default();
        selection.apply(Selection::change([7].into(), Some(7), items()));
        selection.select_keys([9, 7, 1, 9]);
        assert_eq!(selected(&selection), [1, 7, 9], "in the list's order, once each");
        assert_eq!(selection.anchor(), Some(&7));
        selection.select_keys([3]);
        assert_eq!(selection.anchor(), None, "the anchor's key went");
        selection.select(6);
        assert_eq!((selection.only(), selection.anchor()), (Some(&6), Some(&6)));
    }

    #[test]
    fn remove_retain_and_clear_keep_the_anchor_only_where_its_key_survives() {
        let mut selection = Selection::default();
        selection.apply(Selection::change([1, 2, 3, 4].into(), Some(3), items()));
        selection.remove(&1);
        assert_eq!((selected(&selection), selection.anchor()), (vec![2, 3, 4], Some(&3)));
        selection.retain(|key| key % 2 == 0);
        assert_eq!((selected(&selection), selection.anchor()), (vec![2, 4], None));
        selection.clear();
        assert!(selection.is_empty() && selection.anchor().is_none());
    }

    #[test]
    fn pruning_unselects_only_the_keys_the_items_lost_and_keeps_the_order() {
        let mut selection = Selection::default();
        selection.apply(Selection::change([1, 5, 8].into(), Some(5), items()));
        let fewer: Keys<u32> = [0, 1, 2, 8].into();
        let change = selection.without(&HashSet::from([5, 9]), fewer.clone());
        assert_eq!((change.keys().to_vec(), change.anchor()), (vec![1, 8], None));
        assert!(change.items.same_list(&fewer), "select all takes the items after the change");
        let change = selection.without(&HashSet::from([1]), fewer);
        assert_eq!((change.keys().to_vec(), change.anchor()), (vec![5, 8], Some(&5)));
    }

    #[test]
    fn clones_share_their_keys_and_equal_selections_compare_equal() {
        let mut selection = Selection::default();
        selection.apply(Selection::change((0..1_000).collect(), Some(0), (0..1_000).collect()));
        let copy = selection.clone();
        assert!(copy.keys().same_list(&selection.keys()), "a clone copies no key");
        assert_eq!(copy, selection);
        assert_eq!(
            format!("{:?}", Selection::<u8>::default()),
            "Selection { keys: [], anchor: None, .. }"
        );
    }
}
