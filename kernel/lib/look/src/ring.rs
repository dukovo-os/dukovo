// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ring under the mark on the startup screen (ADR 0964): a faint track
//! all the way round, and an arc from the top, clockwise, that fills as the
//! start goes on, with round ends and a gradient from light blue at its top
//! left to blue at its bottom right. The design's ring spins; the kernel
//! has no timer to spin it by while it starts, so its arc shows how far the
//! start has come instead.
//!
//! The shapes are the design's, a circle of radius 11 and stroke 3 in a box
//! 32 wide, drawn at the box's size in pixels. Each pixel is sampled 4x4
//! times against the band and the arc's ends, in 64ths of a pixel, so the
//! edges are smooth without any floating point; where the arc ends is found
//! from a sine table made when the crate is built.

use crate::color::{self, Rgb};

/// Steps of the sine table in a quarter turn.
const QUARTER: usize = 256;
/// Steps in a whole turn.
const TURN: usize = 4 * QUARTER;

/// The sine of each step of a quarter turn, in 2^14ths.
static SINE: [i32; QUARTER + 1] = sine_table();

/// Sine by its Taylor series in 2^32nds fixed point, to the 13th power,
/// which is closer than a 2^14th over a quarter turn.
const fn sine_table() -> [i32; QUARTER + 1] {
    // Pi in 2^32nds.
    const PI: i128 = 13_493_037_705;
    let mut table = [0; QUARTER + 1];
    let mut step = 0;
    while step <= QUARTER {
        let x = PI * step as i128 / (2 * QUARTER as i128);
        let x2 = (x * x) >> 32;
        // x - x^3/3! + x^5/5! - ..., each term from the one before.
        let (mut term, mut sum, mut n) = (x, x, 1);
        while n < 13 {
            term = -((term * x2) >> 32) / ((n + 1) * (n + 2));
            sum += term;
            n += 2;
        }
        table[step] = ((sum + (1 << 17)) >> 18) as i32;
        step += 1;
    }
    table
}

/// The sine of `step` of [`TURN`] steps of a turn, in 2^14ths.
fn sine(step: usize) -> i32 {
    let step = step % TURN;
    match step / QUARTER {
        0 => SINE[step],
        1 => SINE[2 * QUARTER - step],
        2 => -SINE[step - 2 * QUARTER],
        _ => -SINE[TURN - step],
    }
}

/// A ring in a square box.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    size: usize,
}

/// A ring with its arc filled to a point, from [`Ring::at`].
#[derive(Clone, Copy, Debug)]
pub struct RingAt {
    ring: Ring,
    /// How far the arc goes: none, part of the way, or all round.
    fill: Fill,
}

#[derive(Clone, Copy, Debug)]
enum Fill {
    None,
    /// Up to a point short of a whole turn: the end of the arc, from the
    /// center in 64ths of a pixel, and whether it is past half a turn.
    Part {
        end: (i64, i64),
        past_half: bool,
    },
    All,
}

impl Ring {
    /// The ring of a box `size` pixels square: 40 on the startup screen,
    /// at its scale.
    #[must_use]
    pub fn new(size: usize) -> Ring {
        Ring { size }
    }

    /// The box's side in pixels.
    #[must_use]
    pub fn size(&self) -> usize {
        self.size
    }

    /// The center, in 64ths of a pixel from the box's top left.
    fn center(self) -> i64 {
        self.size as i64 * 32
    }

    /// The radius of the band's middle, in 64ths: 11 of 32 of the box.
    fn radius(self) -> i64 {
        self.size as i64 * 22
    }

    /// Half the band's width, in 64ths: 1.5 of 32 of the box.
    fn half_band(self) -> i64 {
        self.size as i64 * 3
    }

    /// The ring with its arc filled to `per_mille` of 1000 of a turn.
    #[must_use]
    pub fn at(&self, per_mille: u32) -> RingAt {
        let fill = match per_mille {
            0 => Fill::None,
            1000.. => Fill::All,
            _ => {
                let step = (per_mille as usize * TURN + 500) / 1000;
                let radius = self.radius();
                // Clockwise from the top, with y down.
                let end = (
                    (radius * i64::from(sine(step))) >> 14,
                    (-radius * i64::from(sine(step + QUARTER))) >> 14,
                );
                Fill::Part { end, past_half: step > TURN / 2 }
            }
        };
        RingAt { ring: *self, fill }
    }
}

impl RingAt {
    /// The pixel at `x`, `y` in the box with the ring laid over `under`,
    /// which is what the pixel is without the ring.
    #[must_use]
    pub fn shade(&self, x: usize, y: usize, under: Rgb) -> Rgb {
        let ring = self.ring;
        let (center, radius, half) = (ring.center(), ring.radius(), ring.half_band());
        let (inner, outer) = ((radius - half).pow(2), (radius + half).pow(2));
        let (mut band, mut arc) = (0u32, 0u32);
        for sy in 0..4 {
            for sx in 0..4 {
                let px = x as i64 * 64 + sx * 16 + 8 - center;
                let py = y as i64 * 64 + sy * 16 + 8 - center;
                let distance = px * px + py * py;
                if (inner..=outer).contains(&distance) {
                    band += 1;
                    if self.in_arc(px, py) {
                        arc += 1;
                        continue;
                    }
                }
                if self.on_an_end(px, py, radius, half) {
                    arc += 1;
                }
            }
        }
        if band == 0 && arc == 0 {
            return under;
        }
        let track = color::blend(under, color::WHITE, coverage(color::RING_TRACK_ALPHA, band));
        // The gradient runs along the diagonal of the circle's box, from
        // its top left corner to its bottom right, by the pixel's middle.
        let px = x as i64 * 64 + 32 - center;
        let py = y as i64 * 64 + 32 - center;
        let along = ((px + py + 2 * radius) * 1000 / (4 * radius)).clamp(0, 1000) as u32;
        let shade = color::mix(color::RING_FROM, color::RING_TO, along);
        color::blend(track, shade, coverage(255, arc))
    }

    /// Whether the point `px`, `py` from the center (y down) is within the
    /// arc's angle, from the top clockwise to its end.
    fn in_arc(&self, px: i64, py: i64) -> bool {
        match self.fill {
            Fill::None => false,
            Fill::All => true,
            // Within half a turn: clockwise of the top (x > 0) and not yet
            // at the end. `cross(u, v) > 0` says v is clockwise of u.
            Fill::Part { end, past_half: false } => px > 0 && cross((px, py), end) > 0,
            // Past half a turn: anywhere but between the end and the top.
            Fill::Part { end, past_half: true } => px >= 0 || cross(end, (px, py)) < 0,
        }
    }

    /// Whether the point is within either round end of a part-filled arc.
    fn on_an_end(&self, px: i64, py: i64, radius: i64, half: i64) -> bool {
        let Fill::Part { end, .. } = self.fill else { return false };
        let near = |(ex, ey): (i64, i64)| (px - ex).pow(2) + (py - ey).pow(2) <= half * half;
        near((0, -radius)) || near(end)
    }
}

/// Clockwise turn from `u` to `v` on a screen whose y goes down: positive
/// when `v` is clockwise of `u` by less than half a turn.
fn cross(u: (i64, i64), v: (i64, i64)) -> i64 {
    u.0 * v.1 - u.1 * v.0
}

/// `alpha` for `samples` of 16 covered, rounded.
fn coverage(alpha: u8, samples: u32) -> u8 {
    ((u32::from(alpha) * samples + 8) / 16) as u8
}
