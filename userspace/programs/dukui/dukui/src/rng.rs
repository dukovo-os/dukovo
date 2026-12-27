// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's random generator, which `cx.new_id` and `cx.random` draw from
//! (section 8.4): xoshiro256**, seeded from the system's random bytes, or
//! from a fixed seed in tests so they draw the same on every run.
//! `dukui::Random` (`random.rs`) is the same generator for an app's own
//! draws and promises its method, so nothing here may draw differently.

/// xoshiro256** (Blackman and Vigna, 2018).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rng([u64; 4]);

impl Rng {
    /// A generator seeded from the system's random bytes.
    pub(crate) fn from_system() -> Rng {
        let mut bytes = [0_u8; 32];
        if sysapi::random::fill(&mut bytes).is_err() {
            // A kernel without a ready generator: the time still differs
            // between runs and machines, and IDs need only differ.
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            return Rng::seeded(now.as_nanos() as u64 ^ u64::from(std::process::id()));
        }
        let mut state = [0_u64; 4];
        for (word, chunk) in state.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *word = u64::from_le_bytes(*chunk);
        }
        if state == [0; 4] {
            return Rng::seeded(0);
        }
        Rng(state)
    }

    /// A generator whose draws follow from `seed` alone.
    pub(crate) fn seeded(seed: u64) -> Rng {
        // splitmix64 spreads one word over the four, never all zero.
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        Rng([next(), next(), next(), next()])
    }

    /// Where it stands, as text that [`Rng::at`] reads.
    pub(crate) fn state(&self) -> String {
        self.0.map(|word| format!("{word:016x}")).concat()
    }

    /// A generator that stands at `state`, or none for text that is none.
    pub(crate) fn at(state: &str) -> Option<Rng> {
        let mut words = [0; 4];
        if state.len() != 64 || !state.is_ascii() {
            return None;
        }
        for (word, digits) in words.iter_mut().zip(state.as_bytes().chunks(16)) {
            *word = u64::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
        }
        (words != [0; 4]).then_some(Rng(words))
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    pub(crate) fn next_u128(&mut self) -> u128 {
        (u128::from(self.next_u64()) << 64) | u128::from(self.next_u64())
    }
}

#[cfg(test)]
mod tests {
    use super::Rng;

    #[test]
    fn a_seed_draws_the_same_every_time() {
        let (mut a, mut b) = (Rng::seeded(7), Rng::seeded(7));
        let drawn: Vec<u64> = (0..4).map(|_| a.next_u64()).collect();
        assert_eq!(drawn, (0..4).map(|_| b.next_u64()).collect::<Vec<_>>());
        assert_ne!(drawn[0], drawn[1]);
        assert_ne!(Rng::seeded(8).next_u64(), drawn[0]);
    }

    #[test]
    fn a_generator_goes_on_from_the_state_another_wrote() {
        let mut a = Rng::seeded(7);
        a.next_u64();
        let mut b = Rng::at(&a.state()).expect("a state");
        assert_eq!(a.next_u128(), b.next_u128());
        for none in ["", "7", &"0".repeat(64), &"g".repeat(64), &"é".repeat(32)] {
            assert_eq!(Rng::at(none), None, "{none}");
        }
    }

    #[test]
    fn the_system_seeds_two_generators_apart() {
        assert_ne!(Rng::from_system().next_u128(), Rng::from_system().next_u128());
    }
}
