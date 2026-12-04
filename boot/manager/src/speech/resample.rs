// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the recordings' 22,050 samples a second to the 48,000 an HD Audio
//! output plays (design 1.2 step 1c, 5).
//!
//! Each output sample is a cubic through the four input samples around it
//! (Catmull-Rom), which keeps speech clear where a straight line between
//! two samples would dull it, and costs a few multiplications. The
//! arithmetic is in integers: the boot manager's target has no floating
//! point unit to spare, and the result is the same on every machine.

/// The recordings' rate.
pub const FROM: u32 = 22_050;

/// The output's rate.
pub const TO: u32 = 48_000;

/// The fraction of an input sample's time is kept in `1 / TO` steps; this
/// many bits of it go into the cubic.
const FRACTION_BITS: u32 = 15;

/// Makes [`TO`] samples a second of [`FROM`]: a stream that never ends,
/// fed one input sample at a time.
#[derive(Clone, Debug)]
pub struct Resampler {
    /// The four input samples around the output's time: the one before,
    /// the one at or just before it, and the two after.
    window: [i16; 4],
    /// How far past `window[1]` the next output sample is, in `1 / TO` of
    /// an input sample.
    phase: u32,
}

impl Default for Resampler {
    fn default() -> Self {
        Resampler::new()
    }
}

impl Resampler {
    /// A resampler over silence.
    #[must_use]
    pub const fn new() -> Resampler {
        Resampler { window: [0; 4], phase: 0 }
    }

    /// Makes as many output samples as fit in `out`, taking input samples
    /// from `next` as they are needed. Returns how many it made.
    pub fn fill(&mut self, out: &mut [i16], next: &mut impl FnMut() -> i16) -> usize {
        for sample in out.iter_mut() {
            *sample = self.sample();
            self.phase += FROM;
            while self.phase >= TO {
                self.phase -= TO;
                self.window = [self.window[1], self.window[2], self.window[3], next()];
            }
        }
        out.len()
    }

    /// The output sample at the current time.
    fn sample(&self) -> i16 {
        let t = i64::from(self.phase) * (1 << FRACTION_BITS) / i64::from(TO);
        cubic(self.window, t)
    }
}

/// The Catmull-Rom cubic through `points` at `t` (in `1 << FRACTION_BITS`
/// of the way from `points[1]` to `points[2]`), clamped to a sample's range.
fn cubic(points: [i16; 4], t: i64) -> i16 {
    let [a, b, c, d] = points.map(i64::from);
    // y = b + t (c1 + t (c2 + t c3)) / 2, in Horner's order.
    let c3 = 3 * (b - c) + d - a;
    let c2 = 2 * a - 5 * b + 4 * c - d;
    let c1 = c - a;
    let mut acc = c3;
    acc = c2 + ((acc * t) >> FRACTION_BITS);
    acc = c1 + ((acc * t) >> FRACTION_BITS);
    let y = b + ((acc * t) >> (FRACTION_BITS + 1));
    i16::try_from(y.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resample(input: &[i16], outputs: usize) -> Vec<i16> {
        let mut resampler = Resampler::new();
        let mut at = 0;
        let mut next = || {
            let sample = input.get(at).copied().unwrap_or(0);
            at += 1;
            sample
        };
        let mut out = vec![0; outputs];
        resampler.fill(&mut out, &mut next);
        out
    }

    #[test]
    fn a_second_of_input_makes_a_second_of_output() {
        let mut resampler = Resampler::new();
        let mut taken = 0u32;
        let mut next = || {
            taken += 1;
            0
        };
        let mut out = vec![0; TO as usize];
        resampler.fill(&mut out, &mut next);
        assert_eq!(taken, FROM);
    }

    #[test]
    fn a_steady_level_stays_steady() {
        let out = resample(&[1000; 100], 150);
        // The window fills from silence over its first four inputs.
        assert!(out[20..].iter().all(|&sample| sample == 1000), "{out:?}");
    }

    #[test]
    fn a_sine_stays_the_sine() {
        // 440 Hz at the input's rate, compared with the same sine at the
        // output's times: the cubic follows it within a small error.
        let hertz = 440.0_f64;
        let level = 16_000.0_f64;
        let input: Vec<i16> = (0..2205)
            .map(|n| {
                let time = f64::from(n) / f64::from(FROM);
                (level * (2.0 * std::f64::consts::PI * hertz * time).sin()) as i16
            })
            .collect();
        let out = resample(&input, 4000);
        // The output at time k / TO is the input's three input samples
        // earlier: the window's second point, which the cubic starts from,
        // is three behind the last sample taken.
        let late = 3.0 / f64::from(FROM);
        let mut worst = 0.0_f64;
        for (k, &sample) in out.iter().enumerate().skip(100) {
            let time = k as f64 / f64::from(TO) - late;
            let wanted = level * (2.0 * std::f64::consts::PI * hertz * time).sin();
            worst = worst.max((f64::from(sample) - wanted).abs());
        }
        assert!(worst < 40.0, "worst error {worst}");
    }

    /// The cubic in floating point, clamped: what the integer one must be.
    fn reference(points: [i16; 4], t: f64) -> f64 {
        let [a, b, c, d] = points.map(f64::from);
        let y = b + 0.5
            * t
            * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
        y.clamp(f64::from(i16::MIN), f64::from(i16::MAX))
    }

    #[test]
    fn the_cubic_overshoots_full_scale_steps_clamped_never_wrapped() {
        // Steps between the extremes every two samples make the cubic
        // overshoot past either end; a wrap would land 65,536 away.
        let steps = [i16::MIN, i16::MIN, i16::MAX, i16::MAX, i16::MIN, i16::MIN];
        let mut clamped = 0;
        for window in steps.windows(4) {
            let points = [window[0], window[1], window[2], window[3]];
            for step in 0..=32 {
                let t = i64::from(step) << (FRACTION_BITS - 5);
                let got = f64::from(cubic(points, t));
                let wanted = reference(points, f64::from(step) / 32.0);
                assert!((got - wanted).abs() <= 2.0, "{points:?} at {step}/32: {got} {wanted}");
                clamped +=
                    usize::from(wanted == f64::from(i16::MAX) || wanted == f64::from(i16::MIN));
            }
        }
        assert!(clamped > 2, "the steps overshoot, so some samples are clamped");
    }

    #[test]
    fn the_integer_cubic_is_the_cubic() {
        let points = [-1200, 3400, 9000, -500];
        for step in 0..=64 {
            let t = i64::from(step) << (FRACTION_BITS - 6);
            let got = f64::from(cubic(points, t));
            let wanted = reference(points, f64::from(step) / 64.0);
            assert!((got - wanted).abs() <= 2.0, "at {step}/64: {got} {wanted}");
        }
    }
}
