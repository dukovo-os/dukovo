// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The navy ground with its glow: the design's
//! `radial-gradient(60% 60% at 50% 45%, #0E2547, #050B16 75%)`.
//!
//! The glow is an ellipse 60% of the screen wide and high around a point
//! half way across and 45% of the way down. A pixel's color is the glow's
//! at the center, mixed toward navy by how far out it is, `t`, which is 1
//! on the ellipse; from `t` = 0.75 out it is navy. `t` needs a square
//! root, so [`TABLE`] holds the color for each step of `t` squared, which
//! is two multiplications and an addition from the pixel's place, and
//! needs no division per pixel. The colors are kept with 8 more bits than
//! a screen shows and dithered with a 4x4 ordered pattern, so the glow has
//! no bands; navy itself stays exactly navy.

use crate::color::{GLOW, NAVY, Rgb};

/// The steps of `t` squared in [`TABLE`]: `t` squared is in 2048ths.
const STEPS_PER_UNIT: u64 = 2048;
/// `t` squared from which the ground is navy: 0.75 squared, in 2048ths.
const NAVY_FROM: usize = 1152;

/// The color for each step of `t` squared, from the center out, as 8.8
/// fixed point per channel: the color at the middle of the step.
static TABLE: [[u16; 3]; NAVY_FROM] = table();

/// The 4x4 ordered dither's thresholds, 0 to 15, by row and column.
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

const fn table() -> [[u16; 3]; NAVY_FROM] {
    let mut table = [[0; 3]; NAVY_FROM];
    let mut step = 0;
    while step < NAVY_FROM {
        // `t` at the middle of the step, in 2^14ths: t^2 = (2 step + 1) /
        // 4096, so t * 2^14 = sqrt((2 step + 1) * 2^16).
        let t = ((2 * step as u64 + 1) << 16).isqrt();
        // How far toward navy, in 2^14ths: t / 0.75.
        let toward = t * 4 / 3;
        let mut channel = 0;
        while channel < 3 {
            let (from, to) = (GLOW[channel] as i64 * 256, NAVY[channel] as i64 * 256);
            let value = from + ((to - from) * toward as i64 + (1 << 13)).div_euclid(1 << 14);
            table[step][channel] = value as u16;
            channel += 1;
        }
        step += 1;
    }
    table
}

/// The glow on a screen of a given size.
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    width: usize,
    height: usize,
    /// 2^32 over the ellipse's half width and half height, in 20ths of a
    /// pixel, to take a pixel's distance in those units to a fraction of
    /// the half width in 2^16ths without dividing.
    inverse: (u64, u64),
}

/// A row of the glow, from [`Glow::row`].
#[derive(Clone, Copy, Debug)]
pub struct GlowRow<'a> {
    glow: &'a Glow,
    y: usize,
    /// The row's part of `t` squared, in 2^16ths.
    down: u64,
}

impl Glow {
    /// The glow of a screen `width` by `height` pixels.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Glow {
        // In 20ths of a pixel, the half axes are 12 * width and 12 * height
        // (60% of the screen); at least one, for an empty screen.
        let across = (12 * width as u64).max(1);
        let down = (12 * height as u64).max(1);
        Glow { width, height, inverse: ((1 << 32) / across, (1 << 32) / down) }
    }

    /// The screen's size.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Row `y`.
    #[must_use]
    pub fn row(&self, y: usize) -> GlowRow<'_> {
        // The center is 45% of the way down: 9 * height in 20ths.
        let from = (20 * y as i64 + 10 - 9 * self.height as i64).unsigned_abs();
        // Far beyond the glow is as navy as its edge; keep the square in range.
        let v = ((from * self.inverse.1) >> 16).min(1 << 17);
        GlowRow { glow: self, y, down: (v * v) >> 16 }
    }

    /// The color of the pixel at `x`, `y`.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> Rgb {
        self.row(y).pixel(x)
    }
}

impl GlowRow<'_> {
    /// The color of the pixel at `x` in this row.
    #[must_use]
    pub fn pixel(&self, x: usize) -> Rgb {
        // The center is half way across: 10 * width in 20ths.
        let from = (20 * x as i64 + 10 - 10 * self.glow.width as i64).unsigned_abs();
        let u = ((from * self.glow.inverse.0) >> 16).min(1 << 17);
        // t^2 in 2^16ths, then in 2048ths.
        let squared = ((u * u) >> 16) + self.down;
        let step = (squared * STEPS_PER_UNIT) >> 16;
        if step >= NAVY_FROM as u64 {
            return NAVY;
        }
        let entry = TABLE[step as usize];
        let threshold = u16::from(BAYER[self.y % 4][x % 4]) * 16 + 8;
        [
            ((entry[0] + threshold) >> 8) as u8,
            ((entry[1] + threshold) >> 8) as u8,
            ((entry[2] + threshold) >> 8) as u8,
        ]
    }
}
