// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sines and cosines of whole degrees, in whole numbers.
//!
//! The games move things in whole numbers so that a seed replays the
//! same game on every machine; an angle is a whole number of degrees and
//! its sine comes from a table, scaled by [`ONE`]. A result is brought
//! back to scale with a shift of [`SHIFT`], adding half of [`ONE`] first
//! to round.

/// What the sines and cosines are scaled by: the sine of 90 degrees.
pub const ONE: i64 = 1 << SHIFT;

/// The shift that divides a product with a sine by [`ONE`].
pub const SHIFT: u32 = 14;

/// The sine of whole degrees from 0 to 90, scaled by [`ONE`].
const SINES: [i64; 91] = [
    0, 286, 572, 857, 1143, 1428, 1713, 1997, 2280, 2563, 2845, 3126, 3406, 3686, 3964, 4240, 4516,
    4790, 5063, 5334, 5604, 5872, 6138, 6402, 6664, 6924, 7182, 7438, 7692, 7943, 8192, 8438, 8682,
    8923, 9162, 9397, 9630, 9860, 10087, 10311, 10531, 10749, 10963, 11174, 11381, 11585, 11786,
    11982, 12176, 12365, 12551, 12733, 12911, 13085, 13255, 13421, 13583, 13741, 13894, 14044,
    14189, 14330, 14466, 14598, 14726, 14849, 14968, 15082, 15191, 15296, 15396, 15491, 15582,
    15668, 15749, 15826, 15897, 15964, 16026, 16083, 16135, 16182, 16225, 16262, 16294, 16322,
    16344, 16362, 16374, 16382, 16384,
];

/// The sine of `degrees`, scaled by [`ONE`].
pub fn sine(degrees: i32) -> i64 {
    let turn = degrees.rem_euclid(360);
    match turn {
        0..=90 => SINES[turn as usize],
        91..=180 => SINES[(180 - turn) as usize],
        181..=270 => -SINES[(turn - 180) as usize],
        _ => -SINES[(360 - turn) as usize],
    }
}

/// The cosine of `degrees`, scaled by [`ONE`].
pub fn cosine(degrees: i32) -> i64 {
    sine(degrees + 90)
}

#[cfg(test)]
mod tests {
    use super::{cosine, sine};

    #[test]
    fn the_tables_give_whole_degrees_in_every_quarter() {
        assert_eq!(sine(0), 0);
        assert_eq!(sine(30), 8192);
        assert_eq!(sine(90), 16384);
        assert_eq!(sine(150), 8192);
        assert_eq!(sine(210), -8192);
        assert_eq!(sine(-30), -8192);
        assert_eq!(cosine(60), 8192);
        assert_eq!(cosine(180), -16384);
        assert_eq!(cosine(360), 16384);
    }
}
