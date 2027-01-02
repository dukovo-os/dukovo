// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Chance: a share of a wait, so that a thousand computers which lost a
//! server at once do not all come back at once.

/// A number from 0 to 1.
pub(crate) fn share() -> f64 {
    // Without random numbers the waits are merely alike.
    f64::from(getrandom::u32().unwrap_or(u32::MAX / 2)) / f64::from(u32::MAX)
}

/// Chances that come again, for tests: xorshift, by George Marsaglia.
#[cfg(test)]
pub(crate) struct Chances(u64);

#[cfg(test)]
impl Chances {
    pub(crate) fn new(seed: u64) -> Chances {
        Chances(seed | 1)
    }

    pub(crate) fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % end
    }

    pub(crate) fn of<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }
}
