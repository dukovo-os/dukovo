// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen tint: the screens' white made warmer, as the light of a
//! lamp is, so that a person's eyes are less woken by a screen at night
//! (ADR 1171).
//!
//! A tint is a gain for each of red, green and blue, none over one:
//! alone it is a filter whose matrix has the gains on its diagonal and
//! nothing else, and [`Filter::tinted`] puts a color filter and a tint
//! in one matrix, so both cost what a color filter costs. Its strength is a *warmth*
//! from 0 to 100. Warmth is spread evenly over the mired of the white
//! point (a million over its temperature in kelvins), which is how
//! unlike two whites look to the eye, from 6500 K, the white of a
//! screen, at 0 to 2000 K, a candle, at 100.
//!
//! The gains are a table of the whole numbers a machine with no
//! floating point would find, for every tenth warmth, and the warmths
//! between are interpolated in whole numbers. A test works the table
//! out again from the light of a glowing body.

use crate::filter::Filter;

/// The gains of red, green and blue at warmth 0, 10, 20 and so on up to
/// 100, in a filter's numbers (4096 is one). Red is the largest channel
/// at every temperature in the range, so it stays at one and a tint
/// never makes a screen lighter.
const GAINS: [[i32; 3]; 11] = [
    [4096, 4096, 4096],
    [4096, 3860, 3508],
    [4096, 3633, 2993],
    [4096, 3419, 2542],
    [4096, 3223, 2153],
    [4096, 3041, 1815],
    [4096, 2869, 1514],
    [4096, 2706, 1241],
    [4096, 2551, 986],
    [4096, 2404, 735],
    [4096, 2265, 456],
];

/// How many warmths lie between two rows of [`GAINS`].
const STEP: i32 = 10;

/// A tint: the gains of red, green and blue, in a filter's numbers,
/// none over one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    gains: [i32; 3],
}

impl Tint {
    /// The tint alone, as a filter.
    pub fn filter(self) -> Filter {
        Filter::scaling(self.gains)
    }

    /// The gains of red, green and blue, in a filter's numbers.
    pub(crate) fn gains(self) -> [i32; 3] {
        self.gains
    }
}

/// The tint of `warmth`, 0 to 100, or none if it would change nothing
/// (warmth 0). A warmth over 100 is 100.
pub fn tint(warmth: u8) -> Option<Tint> {
    let warmth = i32::from(warmth.min(100));
    if warmth == 0 {
        return None;
    }
    let (row, along) = ((warmth / STEP) as usize, warmth % STEP);
    let (from, to) = (GAINS[row], GAINS[(row + 1).min(GAINS.len() - 1)]);
    // To the nearest whole number, so that a gain moves by the same
    // amount from either end.
    let gain =
        |channel: usize| (from[channel] * (STEP - along) + to[channel] * along + STEP / 2) / STEP;
    Some(Tint { gains: [gain(0), gain(1), gain(2)] })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The color a tint makes of a pixel's channels all at `value`.
    fn gray(warmth: u8, value: u8) -> [u8; 3] {
        tint(warmth).map_or([value; 3], |tint| tint.filter().color([value; 3]))
    }

    #[test]
    fn no_warmth_is_no_tint() {
        assert_eq!(tint(0), None);
        assert!(tint(1).is_some());
    }

    #[test]
    fn more_than_all_the_warmth_is_all_of_it() {
        assert_eq!(tint(101), tint(100));
        assert_eq!(tint(255), tint(100));
    }

    #[test]
    fn white_turns_warm_and_stays_ordered() {
        for warmth in 1..=100 {
            for value in [1, 60, 128, 200, 255] {
                let [red, green, blue] = gray(warmth, value);
                assert_eq!(red, value, "red at warmth {warmth}");
                assert!(red >= green && green >= blue, "{warmth}: {red} {green} {blue}");
            }
        }
        assert_eq!(gray(100, 0), [0, 0, 0]);
    }

    #[test]
    fn a_warmer_tint_never_makes_a_channel_lighter() {
        let mut before = [255u8; 3];
        for warmth in 1..=100 {
            let white = gray(warmth, 255);
            for channel in 0..3 {
                assert!(white[channel] <= before[channel], "warmth {warmth}, channel {channel}");
            }
            before = white;
        }
        assert!(before[2] < 40, "the warmest white is not yet orange: {before:?}");
    }

    #[test]
    fn the_rows_of_the_table_are_where_their_warmth_is() {
        assert!(GAINS.iter().flatten().all(|gain| (0..=4096).contains(gain)), "a gain over one");
        for (row, gains) in GAINS.iter().enumerate().skip(1) {
            let tint = tint((row * STEP as usize) as u8).unwrap();
            assert_eq!(tint.gains(), *gains);
        }
    }

    #[test]
    fn warmths_between_the_rows_are_between_them() {
        for warmth in 1..100u8 {
            let (low, high) = (warmth / 10, warmth / 10 + 1);
            let filter = tint(warmth).unwrap().filter();
            for channel in 0..3 {
                let mut color = [0u8; 3];
                color[channel] = 255;
                let made = i32::from(filter.color(color)[channel]);
                let (a, b) = (GAINS[low as usize][channel], GAINS[high as usize][channel]);
                let (lowest, highest) = (a.min(b) * 255 / 4096, (a.max(b) * 255 + 4095) / 4096);
                assert!((lowest..=highest).contains(&made), "warmth {warmth}, channel {channel}");
            }
        }
    }

    // The table, worked out from the light of a glowing body: the
    // Planckian locus in CIE 1931 x, y by the cubic fits of Kim, Kim,
    // Lee and others (2002) of x over the temperature, and y over x;
    // linear sRGB by the standard XYZ-to-sRGB matrix with Y of one;
    // divided by the same for 6504 K, the temperature of D65, so that
    // the white of a screen is a gain of one; scaled so that the
    // largest channel is one; and encoded with an exponent of 1/2.2.

    /// CIE 1931 x and y of a glowing body at `kelvin`, 1667 to 25000.
    fn chromaticity(kelvin: f64) -> (f64, f64) {
        let t = kelvin;
        let x = if t < 4000.0 {
            -0.2661239e9 / t.powi(3) - 0.2343589e6 / t.powi(2) + 0.8776956e3 / t + 0.179910
        } else {
            -3.0258469e9 / t.powi(3) + 2.1070379e6 / t.powi(2) + 0.2226347e3 / t + 0.240390
        };
        let y = if t < 2222.0 {
            -1.1063814 * x.powi(3) - 1.34811020 * x.powi(2) + 2.18555832 * x - 0.20219683
        } else if t < 4000.0 {
            -0.9549476 * x.powi(3) - 1.37418593 * x.powi(2) + 2.09137015 * x - 0.16748867
        } else {
            3.0817580 * x.powi(3) - 5.87338670 * x.powi(2) + 3.75112997 * x - 0.37001483
        };
        (x, y)
    }

    /// The linear sRGB of a glowing body's light at `kelvin`, at a
    /// luminance of one.
    fn linear(kelvin: f64) -> [f64; 3] {
        let (x, y) = chromaticity(kelvin);
        let (big_x, big_z) = (x / y, (1.0 - x - y) / y);
        [
            3.2406 * big_x - 1.5372 - 0.4986 * big_z,
            -0.9689 * big_x + 1.8758 + 0.0415 * big_z,
            0.0557 * big_x - 0.2040 + 1.0570 * big_z,
        ]
    }

    #[test]
    fn the_table_is_the_light_of_a_glowing_body() {
        let white = linear(6504.0);
        for (row, gains) in GAINS.iter().enumerate() {
            let warmth = row as f64 * 10.0;
            let mired = 1e6 / 6500.0 + (1e6 / 2000.0 - 1e6 / 6500.0) * warmth / 100.0;
            let mut channels = linear(1e6 / mired);
            for (channel, white) in channels.iter_mut().zip(white) {
                *channel = (*channel / white).max(0.0);
            }
            let largest = channels.iter().copied().fold(0.0, f64::max);
            for (channel, &gain) in gains.iter().enumerate() {
                let worked = (channels[channel] / largest).powf(1.0 / 2.2) * 4096.0;
                assert!(
                    (worked - f64::from(gain)).abs() <= 2.0,
                    "warmth {warmth}, channel {channel}: worked {worked}, table {gain}"
                );
            }
        }
    }
}
