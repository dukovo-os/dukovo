// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Random`], the generator of an app's own draws: a shuffled deck, where a
//! berry lands, today's puzzle. The same seed gives the same draws in every
//! build, on every computer and in every release, so a game is told by its
//! seed and its moves, and a day's puzzle is the same for everybody.
//!
//! It wraps the generator DukUI draws from itself (`rng.rs`), and is not
//! for secrets: its draws tell its state.
//!
//! # The method
//!
//! The method is a promise. It does not change under this name; another one
//! gets a new name. All words are 64 bits, and all sums and products wrap.
//!
//! - **The state** is four words, the next four outputs of SplitMix64
//!   (Steele, Lea and Flood) started at the seed.
//! - **A draw** is the next output of xoshiro256** (Blackman and Vigna) on
//!   that state.
//! - **[`below(count)`](Random::below)** is Lemire's method: with `x` the
//!   upper 32 bits of a draw, take `m = x * count` in 64 bits. While the
//!   lower 32 bits of `m` are less than `(2^32 - count) mod count`, draw `x`
//!   again. The answer is the upper 32 bits of `m`.
//! - **[`shuffle`](Random::shuffle)** is Fisher and Yates from the end: for
//!   `i` from the last index down to 1, swap items `i` and `below(i + 1)`.
//! - **[`pick`](Random::pick)** takes item `below(len)`.
//! - **[`split`](Random::split)** draws once and seeds the new generator with
//!   that draw.
//! - **[`for_day(day, game)`](Random::for_day)** takes SHA-256 of the day as
//!   `YYYY-MM-DD`, a `/` and the game's name in UTF-8. The seed is the first
//!   8 bytes of the digest as a little-endian word.
//!
//! The first five draws, to check another implementation against:
//!
//! | Draw | `from_seed(0)` | `from_seed(1)` | `for_day` 2026-12-26, `"meander"` |
//! |---|---|---|---|
//! | 1 | `99ec5f36cb75f2b4` | `b3f2af6d0fc710c5` | `248ce71e7d5ca361` |
//! | 2 | `bf6e1f784956452a` | `853b559647364cea` | `c860ae839bf7c99d` |
//! | 3 | `1a5f849d4933e6e0` | `92f89756082a4514` | `1c36f56310afd765` |
//! | 4 | `6aa594f1262d2d2c` | `642e1c7bc266a3a7` | `6831fa5ec3e14059` |
//! | 5 | `bba5ad4a1f842e59` | `b27a48e29a233673` | `b540a696ebab5aa4` |

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest as _, Sha256};

use crate::log;
use crate::rng::Rng;
use crate::time::Date;

/// A generator of draws that follow from its seed alone. The module's text
/// gives the method.
///
/// It is kept with serde as 64 hex digits, its state, so a game under way
/// goes on with the draws it would have had.
///
/// ```
/// use dukui::Random;
///
/// let mut random = Random::from_seed(7);
/// let mut deck: Vec<u8> = (0..52).collect();
/// random.shuffle(&mut deck);
/// let column = random.below(28);
/// assert!(column < 28);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Random(Rng);

impl Random {
    /// The generator of `seed`.
    #[must_use]
    pub fn from_seed(seed: u64) -> Random {
        Random(Rng::seeded(seed))
    }

    /// The generator everybody has on `day` for the game named `game`, such
    /// as today's deal. Another name gives other draws on the same day.
    #[must_use]
    pub fn for_day(day: Date, game: &str) -> Random {
        // No day's text holds a `/`, so no two pairs give the same text.
        let digest = Sha256::digest(format!("{day}/{game}"));
        let mut seed = [0; 8];
        seed.copy_from_slice(&digest[..8]);
        Random::from_seed(u64::from_le_bytes(seed))
    }

    /// A number from 0 to `count - 1`, each as likely as any other.
    ///
    /// A `count` of 0 leaves nothing to draw, which is a bug of the
    /// caller's: a debug build panics, and a release build logs it and
    /// answers 0.
    #[must_use]
    #[track_caller]
    pub fn below(&mut self, count: u32) -> u32 {
        if count == 0 {
            log::bug(format_args!("Random::below(0): there is no number below 0"));
            return 0;
        }
        // The products whose lower half is under 2^32 mod count are the ones
        // that make some answers more likely than others.
        let spare = count.wrapping_neg() % count;
        loop {
            let product = (self.0.next_u64() >> 32) * u64::from(count);
            if product as u32 >= spare {
                return (product >> 32) as u32;
            }
        }
    }

    /// One of `items`, each as likely as any other, or none of an empty list.
    /// Of more than `u32::MAX` items, only the first `u32::MAX` are drawn.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            return None;
        }
        items.get(self.index(items.len()))
    }

    /// Puts `items` in a random order, each order as likely as any other the
    /// generator can reach. Past `u32::MAX` items the rest stay where they
    /// are.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        let most = items.len().min(u32::MAX as usize);
        for last in (1..most).rev() {
            let other = self.index(last + 1);
            items.swap(last, other);
        }
    }

    /// A generator of its own, seeded by one draw of this one: what it draws
    /// afterwards, however much, leaves this one's draws as they are. A
    /// game takes one for what must not change the game itself, such as how
    /// a picture is cut.
    #[must_use]
    pub fn split(&mut self) -> Random {
        Random::from_seed(self.0.next_u64())
    }

    /// An index into a list of `len` items, which is at least 1.
    fn index(&mut self, len: usize) -> usize {
        self.below(u32::try_from(len).unwrap_or(u32::MAX)) as usize
    }
}

impl Serialize for Random {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.state())
    }
}

impl<'de> Deserialize<'de> for Random {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Random, D::Error> {
        let state = String::deserialize(deserializer)?;
        Rng::at(&state)
            .map(Random)
            .ok_or_else(|| D::Error::custom("a generator's state is 64 hex digits, not all 0"))
    }
}

#[cfg(test)]
mod tests {
    use super::Random;
    use crate::rng::Rng;
    use crate::time::Date;

    fn draws<const N: usize>(mut rng: Rng) -> [u64; N] {
        std::array::from_fn(|_| rng.next_u64())
    }

    fn today() -> Date {
        Date::new(2026, 12, 26).expect("a day")
    }

    #[test]
    fn the_draws_are_the_ones_the_module_lists() {
        assert_eq!(
            draws(Random::from_seed(0).0),
            [
                0x99ec_5f36_cb75_f2b4,
                0xbf6e_1f78_4956_452a,
                0x1a5f_849d_4933_e6e0,
                0x6aa5_94f1_262d_2d2c,
                0xbba5_ad4a_1f84_2e59,
            ]
        );
        assert_eq!(
            draws(Random::from_seed(1).0),
            [
                0xb3f2_af6d_0fc7_10c5,
                0x853b_5596_4736_4cea,
                0x92f8_9756_082a_4514,
                0x642e_1c7b_c266_a3a7,
                0xb27a_48e2_9a23_3673,
            ]
        );
        assert_eq!(
            draws(Random::for_day(today(), "meander").0),
            [
                0x248c_e71e_7d5c_a361,
                0xc860_ae83_9bf7_c99d,
                0x1c36_f563_10af_d765,
                0x6831_fa5e_c3e1_4059,
                0xb540_a696_ebab_5aa4,
            ]
        );
    }

    #[test]
    fn splitmix64_and_xoshiro256_give_their_published_numbers() {
        let state = |seed| Rng::seeded(seed).state();
        assert_eq!(state(0), "e220a8397b1dcdaf6e789e6aa1b965f406c45d188009454ff88bb8a8724c81ec");
        let words: [u64; 4] = [
            6_457_827_717_110_365_317,
            3_203_168_211_198_807_973,
            9_817_491_932_198_370_423,
            4_593_380_528_125_082_431,
        ];
        assert_eq!(state(1_234_567), words.map(|word| format!("{word:016x}")).concat());
        let one_to_four = [1_u64, 2, 3, 4].map(|word| format!("{word:016x}")).concat();
        assert_eq!(
            draws(Rng::at(&one_to_four).expect("a state")),
            [
                11520,
                0,
                1_509_978_240,
                1_215_971_899_390_074_240,
                1_216_172_134_540_287_360,
                607_988_272_756_665_600,
                16_172_922_978_634_559_625,
                8_476_171_486_693_032_832,
                10_595_114_339_597_558_777,
                2_904_607_092_377_533_576,
            ]
        );
    }

    #[test]
    fn a_day_and_a_name_each_give_other_draws() {
        let mine = Random::for_day(today(), "meander");
        assert_eq!(mine, Random::for_day(today(), "meander"));
        assert_ne!(mine, Random::for_day(today(), "mosaic"));
        assert_ne!(mine, Random::for_day(today().plus_days(1), "meander"));
    }

    #[test]
    fn a_number_below_a_count_is_drawn_as_the_method_says() {
        let mut random = Random::from_seed(0);
        let drawn: Vec<u32> = (0..8).map(|_| random.below(6)).collect();
        assert_eq!(drawn, [3, 4, 0, 2, 4, 5, 2, 3]);
        assert_eq!(random.below(1), 0);
    }

    #[test]
    fn a_large_count_has_no_favorite_third() {
        // Three quarters of 2^32: the remainder of a draw would land in the
        // first third half of the time.
        let count = 3 << 30;
        let mut random = Random::from_seed(3);
        let low = (0..3000).filter(|_| random.below(count) < count / 3).count();
        assert!((900..1100).contains(&low), "{low} of 3000");
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "Random::below(0)")]
    fn a_count_of_nothing_is_the_callers_bug() {
        let _ = Random::from_seed(0).below(0);
    }

    #[test]
    fn a_shuffle_keeps_every_item_and_goes_from_the_end() {
        let mut items: Vec<u8> = (0..8).collect();
        Random::from_seed(0).shuffle(&mut items);
        assert_eq!(items, [1, 6, 3, 7, 2, 0, 5, 4]);
        let mut none: [u8; 0] = [];
        let mut random = Random::from_seed(0);
        random.shuffle(&mut none);
        random.shuffle(&mut [1]);
        assert_eq!(random, Random::from_seed(0), "nothing to order draws nothing");
    }

    #[test]
    fn a_pick_is_an_item_or_none_of_an_empty_list() {
        let mut random = Random::from_seed(0);
        assert_eq!(random.pick::<u8>(&[]), None);
        assert_eq!(random.pick(&['a', 'b', 'c', 'd', 'e', 'f']), Some(&'d'));
    }

    #[test]
    fn a_split_stream_leaves_the_first_as_it_is() {
        let mut first = Random::from_seed(5);
        let mut other = first.clone();
        let mut split = first.split();
        let mut unused = other.split();
        for _ in 0..100 {
            let _ = split.below(10);
        }
        assert_eq!(first, other);
        assert_ne!(split, unused);
        assert_ne!(unused.below(1000), first.below(1000));
    }

    #[test]
    fn a_kept_generator_goes_on_where_it_stood() {
        let mut random = Random::from_seed(9);
        let _ = random.below(10);
        let kept = serde_json::to_string(&random).expect("text");
        assert_eq!(kept.len(), 66, "64 hex digits in quotes");
        let mut back: Random = serde_json::from_str(&kept).expect("a generator");
        assert_eq!(back, random);
        assert_eq!(back.below(1000), random.below(1000));
        assert!(serde_json::from_str::<Random>("\"7\"").is_err());
    }
}
