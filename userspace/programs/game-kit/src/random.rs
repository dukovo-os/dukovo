// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Seeded random numbers: Melissa O'Neill's PCG32 (PCG-XSH-RR, 64 bits of
//! state, 32-bit output).
//!
//! A seed is how a test, or two friends, replay a game, so the same seed
//! gives the same numbers on every machine and in every version of the
//! crate. Changing the generator, the stream or [`Random::below`]'s way of
//! avoiding bias would break every saved seed; the tests pin the
//! reference output of the paper's demo program for that reason.

use std::io;
use std::num::NonZeroU32;

/// The multiplier of the 64-bit linear congruential step.
const MULTIPLIER: u64 = 6_364_136_223_846_793_005;

/// The stream every seeded generator uses: the paper's default increment,
/// 1442695040888963407, is `(STREAM << 1) | 1`.
const STREAM: u64 = 721_347_520_444_481_703;

/// A PCG32 generator.
#[derive(Clone, Debug)]
pub struct Random {
    state: u64,
    increment: u64,
}

impl Random {
    /// The generator that `seed` always starts: equal seeds give equal
    /// sequences.
    #[must_use]
    pub fn seeded(seed: u64) -> Random {
        Random::with_stream(seed, STREAM)
    }

    /// A generator seeded from the system's random bytes.
    ///
    /// # Errors
    ///
    /// What the system's random source fails with.
    pub fn from_system() -> io::Result<Random> {
        let seed = sysapi::random::bytes::<8>()?;
        Ok(Random::seeded(u64::from_le_bytes(seed)))
    }

    /// `pcg32_srandom_r`: the reference seeding from a state and a stream.
    fn with_stream(state: u64, stream: u64) -> Random {
        let mut random = Random { state: 0, increment: (stream << 1) | 1 };
        random.next_u32();
        random.state = random.state.wrapping_add(state);
        random.next_u32();
        random
    }

    /// The next 32 random bits.
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(MULTIPLIER).wrapping_add(self.increment);
        // The casts keep the low 32 bits of a value shifted to fit them,
        // and the top 5 bits as the rotation, as the reference does.
        let mixed = (((old >> 18) ^ old) >> 27) as u32;
        let rotation = (old >> 59) as u32;
        mixed.rotate_right(rotation)
    }

    /// A number from 0 up to but not including `bound`, every value equally
    /// likely. Draws that would favor the low values are thrown away.
    pub fn below(&mut self, bound: NonZeroU32) -> u32 {
        let bound = bound.get();
        // 2^32 mod bound numbers at the bottom of the range are left over
        // after the last whole run of `bound` values; skipping them
        // removes the bias.
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let draw = self.next_u32();
            if draw >= threshold {
                return draw % bound;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Random;
    use std::num::NonZeroU32;

    fn bound(n: u32) -> NonZeroU32 {
        NonZeroU32::new(n).unwrap()
    }

    #[test]
    fn the_reference_program_gives_the_same_numbers() {
        let mut random = Random::with_stream(42, 54);
        let first_six: Vec<u32> = (0..6).map(|_| random.next_u32()).collect();
        assert_eq!(
            first_six,
            [0xa15c_02b7, 0x7b47_f409, 0xba1d_3330, 0x83d2_f293, 0xbfa4_784b, 0xcbed_606e]
        );
    }

    #[test]
    fn a_seed_repeats_its_sequence() {
        let mut first = Random::seeded(7);
        let mut second = Random::seeded(7);
        for _ in 0..100 {
            assert_eq!(first.next_u32(), second.next_u32());
        }
    }

    #[test]
    fn different_seeds_give_different_sequences() {
        let mut first = Random::seeded(7);
        let mut second = Random::seeded(8);
        assert!((0..8).any(|_| first.next_u32() != second.next_u32()));
    }

    #[test]
    fn below_stays_under_its_bound_and_reaches_every_value() {
        let mut random = Random::seeded(1);
        let mut seen = [false; 7];
        for _ in 0..1000 {
            let value = random.below(bound(7));
            assert!(value < 7);
            seen[value as usize] = true;
        }
        assert!(seen.iter().all(|&reached| reached));
    }

    #[test]
    fn a_bound_of_one_always_gives_zero() {
        let mut random = Random::seeded(3);
        assert!((0..20).all(|_| random.below(bound(1)) == 0));
    }

    #[test]
    fn below_is_even_for_a_bound_that_does_not_divide_two_to_the_32() {
        let mut random = Random::seeded(5);
        let mut counts = [0u32; 3];
        for _ in 0..30_000 {
            counts[random.below(bound(3)) as usize] += 1;
        }
        assert!(counts.iter().all(|&count| (9_500..10_500).contains(&count)));
    }

    #[test]
    fn the_system_gives_a_generator() {
        let mut first = Random::from_system().unwrap();
        let mut second = Random::from_system().unwrap();
        assert!((0..4).any(|_| first.next_u32() != second.next_u32()));
    }
}
