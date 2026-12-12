// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A selection's keys, shared rather than copied (section 9.4).

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// The keys of a selection, or of the items a model's command touched: a
/// shared list that clones in constant time and compares by identity
/// first. A control that offers `Delete { notes: self.selection.keys() }`
/// costs nothing per view however many rows are selected, and when a
/// list's `items` returns the same `Keys` as last time, DukUI knows
/// nothing changed without reading them.
///
/// It is made from a `Vec`, an array or an iterator (`[note].into()`,
/// `.collect()`); `Keys::new()` is empty. It reads as a slice.
pub struct Keys<K>(Arc<[K]>);

impl<K> Keys<K> {
    /// No keys.
    #[must_use]
    pub fn new() -> Keys<K> {
        Keys(Arc::new([]))
    }

    /// Whether `self` and `other` are the same shared list, which a view
    /// asks before it compares two lists key by key.
    #[must_use]
    pub fn same_list(&self, other: &Keys<K>) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<K> Clone for Keys<K> {
    fn clone(&self) -> Keys<K> {
        Keys(Arc::clone(&self.0))
    }
}

impl<K> Default for Keys<K> {
    fn default() -> Keys<K> {
        Keys::new()
    }
}

impl<K> Deref for Keys<K> {
    type Target = [K];

    fn deref(&self) -> &[K] {
        &self.0
    }
}

impl<K: PartialEq> PartialEq for Keys<K> {
    fn eq(&self, other: &Keys<K>) -> bool {
        self.same_list(other) || self.0[..] == other.0[..]
    }
}

impl<K: Eq> Eq for Keys<K> {}

impl<K: fmt::Debug> fmt::Debug for Keys<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<K> From<Vec<K>> for Keys<K> {
    fn from(keys: Vec<K>) -> Keys<K> {
        Keys(keys.into())
    }
}

impl<K, const N: usize> From<[K; N]> for Keys<K> {
    fn from(keys: [K; N]) -> Keys<K> {
        Keys(Arc::from(Vec::from(keys)))
    }
}

impl<K> FromIterator<K> for Keys<K> {
    fn from_iter<I: IntoIterator<Item = K>>(keys: I) -> Keys<K> {
        Keys(keys.into_iter().collect())
    }
}

impl<'a, K> IntoIterator for &'a Keys<K> {
    type Item = &'a K;
    type IntoIter = std::slice::Iter<'a, K>;

    fn into_iter(self) -> std::slice::Iter<'a, K> {
        self.0.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::Keys;

    #[test]
    fn a_clone_is_the_same_list() {
        let keys: Keys<u64> = (1..=3).collect();
        let clone = keys.clone();
        assert!(keys.same_list(&clone));
        assert_eq!(&clone[..], [1, 2, 3]);
    }

    #[test]
    fn different_lists_compare_by_their_keys() {
        let keys = Keys::from(vec![4_u64, 5]);
        let same = Keys::from([4_u64, 5]);
        assert!(!keys.same_list(&same));
        assert_eq!(keys, same);
        assert_ne!(keys, Keys::from([5_u64, 4]));
        assert_eq!(Keys::<u64>::new(), Keys::default());
        assert!(Keys::<u64>::new().is_empty());
    }

    #[test]
    fn keys_read_as_a_slice_and_print_as_a_list() {
        let keys = Keys::from([7_u64, 9]);
        assert_eq!(keys.first(), Some(&7));
        assert_eq!((&keys).into_iter().sum::<u64>(), 16);
        assert_eq!(format!("{keys:?}"), "[7, 9]");
    }
}
