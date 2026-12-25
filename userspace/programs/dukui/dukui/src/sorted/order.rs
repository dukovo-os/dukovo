// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One order of a `Sorted`: the keys in sort order, each key's sort key,
//! and how many keys each section holds.

use std::collections::HashMap;
use std::hash::Hash;

use crate::Keys;

/// Gives the section a sort key falls in.
pub(super) type SectionOf<'a, S, X> = &'a dyn Fn(&S) -> X;

/// The keys of a `Sorted` in the order of their sort keys.
pub(super) struct Order<K, S, X> {
    pub(super) keys: Keys<K>,
    /// The sort key each key was placed by, which finds its position again
    /// when it moves or leaves.
    sort_keys: HashMap<K, S>,
    /// Each section in order, with how many keys it holds.
    pub(super) sections: Vec<(X, usize)>,
}

impl<K, S, X> Order<K, S, X> {
    pub(super) fn new() -> Order<K, S, X> {
        Order { keys: Keys::new(), sort_keys: HashMap::new(), sections: Vec::new() }
    }
}

impl<K: Hash + Eq + Clone, S: Ord, X: PartialEq> Order<K, S, X> {
    /// The order of the keys of `keys` that `key_of` gives a sort key, in
    /// O(n log n). A key given twice is placed once.
    pub(super) fn build(
        keys: impl Iterator<Item = K>,
        key_of: &dyn Fn(&K) -> Option<S>,
        section_of: SectionOf<'_, S, X>,
    ) -> Order<K, S, X> {
        // The table has its room at once: one that grows holds its content
        // twice for a moment, which counts with 100,000 keys.
        let keys: Vec<K> = keys.collect();
        let mut sort_keys = HashMap::with_capacity(keys.len());
        for key in keys {
            if !sort_keys.contains_key(&key)
                && let Some(sort_key) = key_of(&key)
            {
                sort_keys.insert(key, sort_key);
            }
        }
        let mut placed: Vec<(&S, &K)> =
            sort_keys.iter().map(|(key, sort_key)| (sort_key, key)).collect();
        placed.sort_unstable_by_key(|(sort_key, _)| *sort_key);
        debug_assert!(
            placed.windows(2).all(|pair| pair[0].0 != pair[1].0),
            "two keys have the same sort key, so their order is not defined"
        );
        let mut sections: Vec<(X, usize)> = Vec::new();
        for (sort_key, _) in &placed {
            let section = section_of(sort_key);
            match sections.last_mut() {
                Some((last, count)) if *last == section => *count += 1,
                _ => {
                    debug_assert!(
                        sections.iter().all(|(held, _)| *held != section),
                        "the sort order does not keep each section's keys together"
                    );
                    sections.push((section, 1));
                }
            }
        }
        let keys = placed.into_iter().map(|(_, key)| key.clone()).collect();
        Order { keys, sort_keys, sections }
    }

    /// The position `sort_key` has, or would have, in the order.
    fn place(&self, sort_key: &S) -> usize {
        self.keys.partition_point(|held| self.sort_keys[held] < *sort_key)
    }

    /// The position of `key`, or `None` when it is not in the order.
    pub(super) fn position(&self, key: &K) -> Option<usize> {
        let sort_key = self.sort_keys.get(key)?;
        // What `follow` added is not where its sort key puts it, and may
        // lead the search for another key astray.
        let anywhere = || self.keys.iter().position(|held| held == key);
        self.found(key, sort_key).or_else(anywhere)
    }

    /// The position of `key` if it is where `sort_key` puts it.
    fn found(&self, key: &K, sort_key: &S) -> Option<usize> {
        // Keys whose sort keys are equal (an app's bug, which `apply`
        // reports) stand together: the key is found among them.
        let mut at = self.place(sort_key);
        while self.keys.get(at).is_some_and(|held| held != key && self.sort_keys[held] == *sort_key)
        {
            at += 1;
        }
        (self.keys.get(at) == Some(key)).then_some(at)
    }

    /// Makes `key` hold the sort key `new`, or leave the order for `None`,
    /// in O(log n).
    pub(super) fn apply(&mut self, key: &K, new: Option<S>, section_of: SectionOf<'_, S, X>) {
        match (self.sort_keys.get(key), &new) {
            (None, None) => return,
            (Some(old), Some(new)) if old == new => return,
            (Some(old), _) => debug_assert!(
                self.found(key, old).is_some(),
                "the key is not where its sort key puts it"
            ),
            _ => {}
        }
        self.remove(key, section_of);
        let Some(sort_key) = new else { return };
        let at = self.place(&sort_key);
        // The key goes before any it ties with, so a tie is the key after.
        let ties = self.keys.get(at).is_some_and(|held| self.sort_keys[held] == sort_key);
        self.insert(key.clone(), sort_key, section_of);
        if ties {
            crate::log::bug(format_args!(
                "two items of a `Sorted` have the same sort key, so their order is not \
                 defined; make the item's own key the sort key's last part"
            ));
        }
    }

    /// As [`apply`](Self::apply), but while another order is on its way that
    /// `new` may belong to. Sort keys of two orders may contradict each
    /// other (the same names, one order turned), so none of them says where
    /// the other's keys go: what is new stands at the end of its section,
    /// and what has changed stays where it is.
    pub(super) fn follow(&mut self, key: &K, new: Option<S>, section_of: SectionOf<'_, S, X>) {
        let Some(sort_key) = new else { return self.remove(key, section_of) };
        if self.sort_keys.contains_key(key) {
            return;
        }
        let section = section_of(&sort_key);
        let slot = self.sections.iter().position(|(held, _)| *held == section);
        let slot = slot.unwrap_or_else(|| {
            self.sections.push((section, 0));
            self.sections.len() - 1
        });
        let at = self.sections[..=slot].iter().map(|(_, count)| count).sum();
        self.sections[slot].1 += 1;
        self.keys.insert(at, key.clone());
        self.sort_keys.insert(key.clone(), sort_key);
    }

    /// Takes `key` out of the order if it is in it.
    fn remove(&mut self, key: &K, section_of: SectionOf<'_, S, X>) {
        let Some(at) = self.position(key) else { return };
        let section = section_of(&self.sort_keys[key]);
        self.keys.remove(at);
        self.sort_keys.remove(key);
        let slot = self.section_slot(&section);
        self.sections[slot].1 -= 1;
        if self.sections[slot].1 == 0 {
            self.sections.remove(slot);
        }
    }

    /// Puts `key` in the order by `sort_key`.
    fn insert(&mut self, key: K, sort_key: S, section_of: SectionOf<'_, S, X>) {
        let at = self.place(&sort_key);
        let section = section_of(&sort_key);
        self.keys.insert(at, key.clone());
        self.sort_keys.insert(key, sort_key);
        if let Some(slot) = self.sections.iter().position(|(held, _)| *held == section) {
            debug_assert!(
                self.borders(at, &section, section_of),
                "the sort order does not keep each section's keys together"
            );
            self.sections[slot].1 += 1;
            return;
        }
        debug_assert!(
            !self.splits_section(at, section_of),
            "the sort order does not keep each section's keys together"
        );
        // A section with no keys yet starts right after the section of the
        // key before it.
        let slot =
            at.checked_sub(1).map_or(0, |before| self.section_slot_at(before, section_of) + 1);
        self.sections.insert(slot, (section, 1));
    }

    /// The section of the key at `at`, if there is one.
    fn section_at(&self, at: usize, section_of: SectionOf<'_, S, X>) -> Option<X> {
        self.keys.get(at).map(|key| section_of(&self.sort_keys[key]))
    }

    /// Where the section of the key at `at` is in `sections`.
    fn section_slot_at(&self, at: usize, section_of: SectionOf<'_, S, X>) -> usize {
        let section = self.section_at(at, section_of);
        self.section_slot(&section.unwrap_or_else(|| unreachable!("the position is in the list")))
    }

    /// Whether the key at `at` is next to a key of `section`.
    fn borders(&self, at: usize, section: &X, section_of: SectionOf<'_, S, X>) -> bool {
        let before = at.checked_sub(1).and_then(|before| self.section_at(before, section_of));
        before.as_ref() == Some(section)
            || self.section_at(at + 1, section_of).as_ref() == Some(section)
    }

    /// Whether the key at `at` sits inside one section's keys.
    fn splits_section(&self, at: usize, section_of: SectionOf<'_, S, X>) -> bool {
        let before = at.checked_sub(1).and_then(|before| self.section_at(before, section_of));
        before.is_some() && before == self.section_at(at + 1, section_of)
    }

    /// Where the counted section `section` is in `sections`.
    fn section_slot(&self, section: &X) -> usize {
        self.sections
            .iter()
            .position(|(held, _)| held == section)
            .unwrap_or_else(|| unreachable!("every key's section is counted"))
    }
}
