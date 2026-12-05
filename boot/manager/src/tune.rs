// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tune the install stick's menu plays as it shows (ADR 0324), for a
//! person who cannot see the screen, and the tones that say speech cannot
//! play.
//!
//! It is GRUB's `play 480 523 1 659 1 784 1 1047 2` in
//! `image/grub/live.cfg.in`: a tempo of 480 beats a minute, then each
//! pitch in hertz with its length in beats. The program plays [`RISING`]
//! through `efiapi::speaker::tone`.

/// One tone of a tune.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    /// The pitch in hertz.
    pub hertz: u32,
    /// How long it sounds, in milliseconds.
    pub milliseconds: u32,
}

/// A beat at 480 beats a minute.
const BEAT_MS: u32 = 60_000 / 480;

/// The rising tune: three short tones and a long one.
pub const RISING: [Note; 4] = [
    Note { hertz: 523, milliseconds: BEAT_MS },
    Note { hertz: 659, milliseconds: BEAT_MS },
    Note { hertz: 784, milliseconds: BEAT_MS },
    Note { hertz: 1047, milliseconds: 2 * BEAT_MS },
];

/// The low falling pair that says speech cannot play (design 1.2 step 1c,
/// 4.4): no sound card that plays, or no speech file. The line below the
/// menu says why.
pub const NO_SPEECH: [Note; 2] = [
    Note { hertz: 330, milliseconds: 2 * BEAT_MS },
    Note { hertz: 220, milliseconds: 2 * BEAT_MS },
];

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn the_tune_is_the_one_grub_plays_on_the_stick() {
        let config = include_str!("../../../image/grub/live.cfg.in");
        let line = config.lines().find(|line| line.starts_with("play ")).unwrap();
        let numbers: Vec<u32> =
            line.split_whitespace().skip(1).map(|n| n.parse().unwrap()).collect();
        let (tempo, notes) = numbers.split_first().unwrap();
        let played: Vec<Note> = notes
            .chunks(2)
            .map(|note| Note { hertz: note[0], milliseconds: note[1] * 60_000 / tempo })
            .collect();
        assert_eq!(played, RISING);
    }

    #[test]
    fn every_pitch_is_one_the_timer_can_make() {
        for note in RISING.iter().chain(&NO_SPEECH) {
            // The timer's divisor has 16 bits (`efiapi::speaker::tone`).
            assert!((19..=1_193_182).contains(&note.hertz));
        }
        assert_eq!(RISING.iter().map(|note| note.milliseconds).sum::<u32>(), 625);
    }
}
