// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sets of a controller's volumes or disks, by the numbers it gives them.

/// A set of target IDs of volumes, or of device IDs of disks: numbers below
/// 256, the most of either that the firmware keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdSet([u64; 4]);

impl IdSet {
    /// The empty set.
    pub const fn new() -> IdSet {
        IdSet([0; 4])
    }

    /// Where `id` is kept: a word and a bit of it.
    fn place(id: u16) -> Option<(usize, u64)> {
        (id < 256).then(|| (usize::from(id >> 6), 1 << (id & 63)))
    }

    /// Puts `id` in; one too large is left out.
    pub fn insert(&mut self, id: u16) {
        if let Some((word, bit)) = Self::place(id) {
            self.0[word] |= bit;
        }
    }

    /// Takes `id` out.
    pub fn remove(&mut self, id: u16) {
        if let Some((word, bit)) = Self::place(id) {
            self.0[word] &= !bit;
        }
    }

    /// Whether `id` is in it.
    pub fn contains(&self, id: u16) -> bool {
        Self::place(id).is_some_and(|(word, bit)| self.0[word] & bit != 0)
    }

    /// Those in it and not in `other`.
    #[must_use]
    pub fn without(self, other: IdSet) -> IdSet {
        IdSet(core::array::from_fn(|word| self.0[word] & !other.0[word]))
    }

    /// Those both in it and in `other`.
    #[must_use]
    pub fn within(self, other: IdSet) -> IdSet {
        IdSet(core::array::from_fn(|word| self.0[word] & other.0[word]))
    }

    /// The numbers in it, smallest first.
    pub fn iter(&self) -> impl Iterator<Item = u16> + use<> {
        let set = *self;
        (0..256).filter(move |&id| set.contains(id))
    }
}
