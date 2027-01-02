// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! IMA ADPCM, the four-bit coding the recorded voice is kept in (design
//! 4.1): each sample is a nibble that says how far the next one is from
//! the last, in steps that grow while the sound is loud and shrink while it
//! is soft. The step and index tables are the IMA's (Recommended Practices
//! for Enhancing Digital Audio Compatibility in Multimedia Systems, 1992).
//!
//! A clip is its start predictor and start step index, which `clips.toml`
//! and `speech.dat` keep beside its bytes, and the nibbles, the low half
//! of a byte first. The predictor is the value the first nibble is added
//! to, so a clip of N samples holds N nibbles. [`Decoder`] plays one back
//! in the boot manager and in unlock-root(8); [`encode`] (the `make` feature, which `ob boot
//! speech` uses) makes one. When a clip sounds wrong, decode the bytes in
//! `boot/speech/clips/` with the tests' `Decoder` and compare them with
//! what `ob boot speech` recorded.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(any(test, feature = "make"))]
extern crate alloc;

/// How far one nibble moves the step index: by the nibble's low three
/// bits.
const INDEX_CHANGE: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// The step sizes, indexed by the step index.
const STEPS: [u16; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// The highest step index, the last of [`STEPS`].
pub const MAX_INDEX: u8 = 88;

/// The sound a nibble adds to `predictor` at step `index`, and the index
/// after it. The encoder and the decoder both follow this one rule, so
/// that they never drift apart.
fn advance(predictor: i32, index: u8, nibble: u8) -> (i32, u8) {
    let step = i32::from(STEPS[usize::from(index)]);
    let mut change = step >> 3;
    for (bit, part) in [(1, step >> 2), (2, step >> 1), (4, step)] {
        if nibble & bit != 0 {
            change += part;
        }
    }
    let predictor = if nibble & 8 != 0 { predictor - change } else { predictor + change };
    let predictor = predictor.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
    let next = i32::from(index) + i32::from(INDEX_CHANGE[usize::from(nibble & 7)]);
    // `next` is within 0..=88 after the clamp.
    (predictor, next.clamp(0, i32::from(MAX_INDEX)) as u8)
}

/// A clip's samples, decoded one at a time.
#[derive(Clone, Debug)]
pub struct Decoder<'a> {
    predictor: i32,
    index: u8,
    bytes: &'a [u8],
    /// Nibbles taken so far.
    taken: usize,
    /// Samples still to give: the clip's count, or less when `bytes` is
    /// too short to hold it.
    left: usize,
}

impl<'a> Decoder<'a> {
    /// A decoder for the clip of `samples` samples whose nibbles are
    /// `bytes`, starting from `predictor` and step `index` (an index past
    /// [`MAX_INDEX`] is taken as the last). It gives `samples` samples, or
    /// as many as `bytes` holds when that is fewer.
    #[must_use]
    pub fn new(predictor: i16, index: u8, bytes: &'a [u8], samples: usize) -> Decoder<'a> {
        Decoder {
            predictor: i32::from(predictor),
            index: index.min(MAX_INDEX),
            bytes,
            taken: 0,
            left: samples.min(bytes.len().saturating_mul(2)),
        }
    }
}

impl Iterator for Decoder<'_> {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.left == 0 {
            return None;
        }
        let byte = self.bytes[self.taken / 2];
        let nibble = if self.taken.is_multiple_of(2) { byte & 0xf } else { byte >> 4 };
        (self.predictor, self.index) = advance(self.predictor, self.index, nibble);
        self.taken += 1;
        self.left -= 1;
        // The predictor is clamped to `i16`'s range.
        Some(self.predictor as i16)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl ExactSizeIterator for Decoder<'_> {}

/// A clip as the encoder makes it.
#[cfg(any(test, feature = "make"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoded {
    /// The sample the decoder starts from.
    pub predictor: i16,
    /// The step index the decoder starts at.
    pub index: u8,
    /// How many samples the bytes hold.
    pub samples: usize,
    /// The nibbles, the low half of a byte first; the last byte's high
    /// half is zero when the count is odd.
    pub bytes: alloc::vec::Vec<u8>,
}

/// How many samples at the start of a clip set the step it starts at.
#[cfg(any(test, feature = "make"))]
const OPENING: usize = 16;

/// The smallest step index whose largest nibble, one and seven eighths of
/// the step, spans the biggest jump in the first [`OPENING`] samples of
/// `samples`: a clip that starts loud then follows its first notes instead
/// of catching up with them from the smallest step.
#[cfg(any(test, feature = "make"))]
fn opening_index(samples: &[i16]) -> u8 {
    let jump = samples
        .windows(2)
        .take(OPENING)
        .map(|pair| (i32::from(pair[1]) - i32::from(pair[0])).abs())
        .max()
        .unwrap_or(0);
    let index = STEPS.iter().position(|&step| i32::from(step) * 15 / 8 >= jump);
    index.map_or(MAX_INDEX, |index| index as u8)
}

/// The clip for `samples`. It starts at the first sample, at the step its
/// first jumps need, and gives each sample the nibble that the decoder
/// turns into the value nearest to it, the lowest nibble on a tie: the same
/// choice for the same sound, so that `ob boot speech` writes the same
/// bytes each time. An empty clip starts at silence.
#[cfg(any(test, feature = "make"))]
#[must_use]
pub fn encode(samples: &[i16]) -> Encoded {
    let predictor = samples.first().copied().unwrap_or(0);
    let index = opening_index(samples);
    let mut state = (i32::from(predictor), index);
    let mut bytes = alloc::vec::Vec::with_capacity(samples.len().div_ceil(2));
    for (at, &sample) in samples.iter().enumerate() {
        let nibble = (0u8..16)
            .min_by_key(|&nibble| {
                let (heard, _) = advance(state.0, state.1, nibble);
                (heard - i32::from(sample)).abs()
            })
            .unwrap_or(0);
        state = advance(state.0, state.1, nibble);
        if at % 2 == 0 {
            bytes.push(nibble);
        } else {
            let last = bytes.len() - 1;
            bytes[last] |= nibble << 4;
        }
    }
    Encoded { predictor, index, samples: samples.len(), bytes }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// The largest difference between a sample and its decoded value, and
    /// the root mean square of the differences.
    fn error(samples: &[i16]) -> (i32, f64) {
        let clip = encode(samples);
        let heard: Vec<i16> =
            Decoder::new(clip.predictor, clip.index, &clip.bytes, clip.samples).collect();
        assert_eq!(heard.len(), samples.len());
        let worst = samples.iter().zip(&heard).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs());
        let squares: f64 =
            samples.iter().zip(&heard).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
        (worst.max().unwrap_or(0), (squares / samples.len().max(1) as f64).sqrt())
    }

    fn sine(count: usize, hertz: f64, peak: f64) -> Vec<i16> {
        (0..count)
            .map(|at| {
                let turn = at as f64 * hertz / 22_050.0;
                (peak * (turn * core::f64::consts::TAU).sin()).round() as i16
            })
            .collect()
    }

    #[test]
    fn nibbles_worked_out_by_hand_decode_to_the_samples_the_tables_give() {
        // From predictor 0 at index 0 (step 7, so a nibble adds 0 for the
        // size bits it lacks, step/8 = 0):
        //   0x4: change 0 + 7 = 7           -> 7,   index 0 + 2 = 2 (step 9)
        //   0x7: change 1 + 2 + 4 + 9 = 16  -> 23,  index 2 + 8 = 10 (step 19)
        //   0x8: change 19 >> 3 = 2, minus  -> 21,  index 10 - 1 = 9 (step 17)
        //   0xf: change 2 + 4 + 8 + 17 = 31, minus -> -10, index 9 + 8 = 17
        //        (step 37)
        //   0x1: change 37 >> 3 = 4, + 37 >> 2 = 9 = 13 -> 3, index 16
        // The bytes hold the nibbles low half first: 0x74, 0xf8, 0x01.
        let heard: Vec<i16> = Decoder::new(0, 0, &[0x74, 0xf8, 0x01], 5).collect();
        assert_eq!(heard, [7, 23, 21, -10, 3]);
    }

    #[test]
    fn the_index_stops_at_both_ends_of_the_table() {
        // Nibble 0 at index 0 stays at index 0 and adds nothing.
        let flat: Vec<i16> = Decoder::new(100, 0, &[0, 0], 4).collect();
        assert_eq!(flat, [100; 4]);
        // Nibble 7 climbs 8 steps of index each time: 0, 8, 16, ... 88.
        let mut climbing = Decoder::new(0, 0, &[0x77; 16], 32);
        let last = climbing.by_ref().last().unwrap();
        assert_eq!(last, i16::MAX);
        assert_eq!(climbing.index, MAX_INDEX);
    }

    #[test]
    fn the_decoder_clamps_at_the_limits_of_a_sample() {
        let up: Vec<i16> = Decoder::new(i16::MAX - 1, MAX_INDEX, &[0x07], 2).collect();
        assert_eq!(up, [i16::MAX, i16::MAX]);
        let down: Vec<i16> = Decoder::new(i16::MIN + 1, MAX_INDEX, &[0x8f], 2).collect();
        assert_eq!(down, [i16::MIN, i16::MIN]);
    }

    #[test]
    fn the_decoder_never_reads_past_its_bytes() {
        let bytes = [0x21, 0x43];
        assert_eq!(Decoder::new(0, 0, &bytes, 4).count(), 4);
        assert_eq!(Decoder::new(0, 0, &bytes, 100).count(), 4, "a count the bytes cannot hold");
        assert_eq!(Decoder::new(0, 0, &bytes, 3).count(), 3, "an odd count stops mid-byte");
        assert_eq!(Decoder::new(0, 0, &[], 10).count(), 0);
        assert_eq!(Decoder::new(0, 0, &bytes, usize::MAX).len(), 4);
        // An index outside the table is the table's last.
        let wild: Vec<i16> = Decoder::new(0, 255, &[0x00], 1).collect();
        let last: Vec<i16> = Decoder::new(0, MAX_INDEX, &[0x00], 1).collect();
        assert_eq!(wild, last);
    }

    #[test]
    fn silence_comes_back_as_silence() {
        let clip = encode(&[0; 1001]);
        assert_eq!((clip.predictor, clip.index, clip.samples), (0, 0, 1001));
        assert_eq!(clip.bytes.len(), 501);
        assert_eq!(error(&[0; 1001]), (0, 0.0));
    }

    #[test]
    fn a_sine_comes_back_within_a_small_error() {
        // A voice's loud part: 440 Hz at half of full scale, which the
        // coder follows to within 350 of 16,000 (2 %, and 120 on average),
        // and 3 kHz at a tenth, which moves fastest of what speech holds.
        let (worst, mean) = error(&sine(22_050, 440.0, 16_000.0));
        assert!(worst <= 350 && mean <= 120.0, "{worst} {mean}");
        let (worst, mean) = error(&sine(22_050, 3_000.0, 3_000.0));
        assert!(worst <= 350 && mean <= 170.0, "{worst} {mean}");
        // Full scale, which the steps follow to within 150.
        let (worst, _) = error(&sine(2_205, 100.0, f64::from(i16::MAX)));
        assert!(worst <= 150, "{worst}");
    }

    #[test]
    fn a_clip_that_starts_loud_starts_at_the_step_its_jumps_need() {
        // The first jump is 2,000: the first step whose largest nibble,
        // step * 15 / 8, reaches it is 1,166 (index 53).
        let clip = encode(&[0, 2_000, 3_900, 5_600]);
        assert_eq!((clip.predictor, STEPS[usize::from(clip.index)]), (0, 1_166));
        assert_eq!(encode(&[0, 30_000, 0]).index, 81);
        assert_eq!(encode(&[i16::MIN, i16::MAX]).index, MAX_INDEX, "no step spans it: the last");
        assert_eq!(encode(&[5]).index, 0);
        let heard: Vec<i16> =
            Decoder::new(clip.predictor, clip.index, &clip.bytes, clip.samples).collect();
        assert!(heard[1].abs_diff(2_000) < 600, "{heard:?}");
    }

    #[test]
    fn the_same_sound_makes_the_same_bytes_and_an_empty_one_makes_none() {
        let sound = sine(500, 700.0, 9_000.0);
        assert_eq!(encode(&sound), encode(&sound));
        let empty = encode(&[]);
        assert_eq!((empty.predictor, empty.samples, empty.bytes.len()), (0, 0, 0));
        // An odd count leaves the last byte's high half zero.
        let odd = encode(&[1, 2, 3]);
        assert_eq!(odd.bytes.len(), 2);
        assert_eq!(odd.bytes[1] >> 4, 0);
    }
}
