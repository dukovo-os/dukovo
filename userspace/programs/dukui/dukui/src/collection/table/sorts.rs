// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys a table is sorted by, in order (section 13.2 of the design).
//!
//! A [`Sorts`] holds its keys in place, so it is `Copy` when its key type
//! is. The table never sorts anything: a click on a header asks for the
//! sorts that click makes, and the app sorts its data in `run`, comparing
//! with [`Sorts::compare`].

use std::cmp::Ordering;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A table sorts by at most this many keys.
pub const MOST_SORTS: usize = 4;

/// Holds one key of a table's sort, and which way it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sort<K> {
    /// What to sort by: the key a column's `.sort_key` names.
    pub key: K,
    /// Whether the largest comes first.
    pub descending: bool,
}

/// Holds the keys a table is sorted by, the most significant first: at most [`MOST_SORTS`].
///
/// `Sorts::by(FileOrder::Modified).descending().then(FileOrder::Name)` is
/// newest first, then by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sorts<K> {
    first: Sort<K>,
    /// The keys after the first, which are the first free slots' from the
    /// start.
    later: [Option<Sort<K>>; MOST_SORTS - 1],
}

impl<K> Sorts<K> {
    /// Sorts by `key` alone, ascending.
    #[must_use]
    pub fn by(key: K) -> Sorts<K> {
        Sorts { first: Sort { key, descending: false }, later: [const { None }; MOST_SORTS - 1] }
    }

    /// The keys in order.
    pub fn iter(&self) -> impl Iterator<Item = &Sort<K>> {
        std::iter::once(&self.first).chain(self.later.iter().map_while(Option::as_ref))
    }

    /// How many keys there are, from one to [`MOST_SORTS`].
    pub(crate) fn len(&self) -> usize {
        self.iter().count()
    }

    /// The most significant key.
    #[must_use]
    pub fn first(&self) -> &Sort<K> {
        &self.first
    }

    /// Turns the last key in order, which is the last one given that was
    /// not a repeat of an earlier one: the largest comes first.
    #[must_use]
    pub fn descending(mut self) -> Sorts<K> {
        self.last_mut().descending = true;
        self
    }

    fn last_mut(&mut self) -> &mut Sort<K> {
        match self.later.iter_mut().rev().find_map(Option::as_mut) {
            Some(last) => last,
            None => &mut self.first,
        }
    }

    /// Compares `a` and `b` by each key in turn until one of them tells
    /// them apart, as `by` compares them for that key, ascending: a key
    /// that is descending reverses its answer.
    pub fn compare<T: ?Sized>(
        &self,
        a: &T,
        b: &T,
        by: impl Fn(&K, &T, &T) -> Ordering,
    ) -> Ordering {
        for sort in self.iter() {
            let ordering = by(&sort.key, a, b);
            let ordering = if sort.descending { ordering.reverse() } else { ordering };
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
        Ordering::Equal
    }

    /// Flips the direction of the key at `at`.
    fn flip(&mut self, at: usize) {
        let sort = match at {
            0 => Some(&mut self.first),
            _ => self.later.get_mut(at - 1).and_then(Option::as_mut),
        };
        if let Some(sort) = sort {
            sort.descending = !sort.descending;
        }
    }
}

impl<K: PartialEq> Sorts<K> {
    /// Sorts also by `key`, after the keys so far, ascending. A key that
    /// is already there stays where it is, and a fifth key is left out.
    #[must_use]
    pub fn then(mut self, key: K) -> Sorts<K> {
        if self.position(&key).is_none()
            && let Some(free) = self.later.iter_mut().find(|slot| slot.is_none())
        {
            *free = Some(Sort { key, descending: false });
        }
        self
    }

    /// Where `key` is among the keys, from the first.
    #[must_use]
    pub fn position(&self, key: &K) -> Option<usize> {
        self.iter().position(|sort| sort.key == *key)
    }

    /// The sorts a click on the header of `key` asks for, or none when
    /// there is nothing to ask. A plain click sorts by the key alone,
    /// ascending, or flips its direction when it is the first key and
    /// keeps the keys after it. With `extend`, as Shift-click does, a key
    /// that is not yet one becomes the last, which asks for nothing when
    /// there are [`MOST_SORTS`] already, and one that is flips where it is.
    pub(crate) fn clicked(&self, key: K, extend: bool) -> Option<Sorts<K>>
    where
        K: Clone,
    {
        let at = self.position(&key);
        if extend && at.is_none() && self.len() == MOST_SORTS {
            return None;
        }
        let mut next = self.clone();
        match (at, extend) {
            (Some(at), true) | (Some(at @ 0), false) => next.flip(at),
            (_, false) => next = Sorts::by(key),
            (None, true) => next = next.then(key),
        }
        Some(next)
    }
}

/// The keys in order, so that a stored model can hold the sorts of a table,
/// and a recording a command that carries them.
impl<K: Serialize> Serialize for Sorts<K> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.iter())
    }
}

impl<'de, K: Deserialize<'de>> Deserialize<'de> for Sorts<K> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Sorts<K>, D::Error> {
        let mut keys = Vec::<Sort<K>>::deserialize(from)?.into_iter();
        let first = keys.next().ok_or_else(|| D::Error::custom("no key to sort by"))?;
        let sorts = Sorts { first, later: [(); MOST_SORTS - 1].map(|()| keys.next()) };
        match keys.next() {
            None => Ok(sorts),
            Some(_) => Err(D::Error::custom("more keys than a table sorts by")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(sorts: &Sorts<char>) -> Vec<(char, bool)> {
        sorts.iter().map(|sort| (sort.key, sort.descending)).collect()
    }

    #[test]
    fn descending_turns_the_last_key_in_order_and_not_a_key_given_twice() {
        let sorts = Sorts::by('a').then('b').then('a').descending();
        assert_eq!(keys(&sorts), [('a', false), ('b', true)]);
    }

    #[test]
    fn sorting_by_a_key_runs_ascending_alone() {
        let sorts = Sorts::by('a');
        assert_eq!(keys(&sorts), [('a', false)]);
        assert_eq!((sorts.len(), sorts.first().key), (1, 'a'));
    }

    #[test]
    fn then_adds_keys_in_order_and_descending_turns_the_one_given_last() {
        let sorts = Sorts::by('m').descending().then('n').then('o').descending();
        assert_eq!(keys(&sorts), [('m', true), ('n', false), ('o', true)]);
    }

    #[test]
    fn a_fifth_key_is_left_out_and_a_key_already_there_stays_where_it_is() {
        let sorts = Sorts::by('a').then('b').then('c').then('d').then('e').then('a');
        assert_eq!(keys(&sorts), [('a', false), ('b', false), ('c', false), ('d', false)]);
        assert_eq!(sorts.len(), MOST_SORTS);
    }

    #[test]
    fn sorts_of_keys_that_can_be_copied_can_be_copied() {
        let sorts = Sorts::by('a').then('b');
        let copy = sorts;
        assert_eq!(sorts, copy);
    }

    #[test]
    fn compare_runs_the_keys_in_order_until_one_tells_the_two_apart() {
        let by = |key: &char, a: &(u8, u8), b: &(u8, u8)| match key {
            'x' => a.0.cmp(&b.0),
            _ => a.1.cmp(&b.1),
        };
        let sorts = Sorts::by('x').then('y');
        assert_eq!(sorts.compare(&(1, 9), &(2, 0), by), Ordering::Less);
        assert_eq!(sorts.compare(&(2, 1), &(2, 0), by), Ordering::Greater);
        assert_eq!(sorts.compare(&(2, 1), &(2, 1), by), Ordering::Equal);
    }

    #[test]
    fn compare_reverses_the_answer_of_a_descending_key_only() {
        let by = |_: &char, a: &u8, b: &u8| a.cmp(b);
        assert_eq!(Sorts::by('x').descending().compare(&1, &2, by), Ordering::Greater);
        assert_eq!(Sorts::by('x').compare(&1, &2, by), Ordering::Less);
    }

    #[test]
    fn a_plain_click_sorts_by_the_column_alone_ascending() {
        let sorts = Sorts::by('a').descending().then('b');
        assert_eq!(keys(&sorts.clicked('b', false).unwrap()), [('b', false)]);
        assert_eq!(keys(&sorts.clicked('c', false).unwrap()), [('c', false)]);
    }

    #[test]
    fn a_plain_click_on_the_first_key_flips_it_and_keeps_the_keys_after_it() {
        let sorts = Sorts::by('a').then('b');
        let flipped = sorts.clicked('a', false).unwrap();
        assert_eq!(keys(&flipped), [('a', true), ('b', false)]);
        assert_eq!(keys(&flipped.clicked('a', false).unwrap()), [('a', false), ('b', false)]);
    }

    #[test]
    fn a_shift_click_adds_a_key_at_the_end_and_flips_one_that_is_a_key() {
        let sorts = Sorts::by('a');
        let added = sorts.clicked('b', true).unwrap();
        assert_eq!(keys(&added), [('a', false), ('b', false)]);
        assert_eq!(keys(&added.clicked('b', true).unwrap()), [('a', false), ('b', true)]);
        assert_eq!(keys(&added.clicked('a', true).unwrap()), [('a', true), ('b', false)]);
    }

    #[test]
    fn a_shift_click_that_adds_no_key_asks_for_nothing() {
        let full = Sorts::by('a').then('b').then('c').then('d');
        assert_eq!(full.clicked('e', true), None);
    }
    #[test]
    fn sorts_are_stored_as_their_keys_and_only_as_many_as_there_can_be() {
        let sorts = Sorts::by('a').then('b').descending();
        let text = serde_json::to_string(&sorts).unwrap();
        assert_eq!(text, r#"[{"key":"a","descending":false},{"key":"b","descending":true}]"#);
        assert_eq!(serde_json::from_str::<Sorts<char>>(&text).unwrap(), sorts);
        let of = |count: usize| {
            let keys = vec![Sort { key: 'a', descending: false }; count];
            serde_json::from_value::<Sorts<char>>(serde_json::to_value(keys).unwrap())
        };
        assert!(of(0).is_err());
        assert!(of(MOST_SORTS).is_ok());
        assert!(of(MOST_SORTS + 1).is_err());
    }
}
