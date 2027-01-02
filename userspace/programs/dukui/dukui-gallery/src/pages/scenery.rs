// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures made in code, for the pages that show what is done with one.

use dukui::image::Alpha;
use dukui::prelude::*;

/// How large each is, in pixels.
const WIDTH: u16 = 480;
const HEIGHT: u16 = 300;

/// The color of the sky at its top, of the sky at the hills, of the far hills
/// and of the near ones.
const TIMES: [[[u8; 3]; 4]; 3] = [
    [[0x5B, 0x8F, 0xD6], [0xCF, 0xE3, 0xF5], [0x6E, 0x96, 0x8E], [0x2F, 0x62, 0x4C]],
    [[0x2B, 0x2F, 0x6B], [0xF2, 0x9A, 0x5E], [0x6A, 0x4A, 0x78], [0x33, 0x23, 0x4A]],
    [[0x06, 0x0B, 0x22], [0x24, 0x35, 0x6B], [0x1A, 0x26, 0x4A], [0x0B, 0x12, 0x26]],
];

/// Hills under a sky: `time` 0 by day, 1 in the evening and 2 at night.
pub fn hills(time: u32) -> Image {
    painted(time, 0.2 + 0.12 * f64::from(time % 3))
}

/// The evening of [`hills`] with its sun nearer to the hills, and nothing
/// else changed.
pub fn later_evening() -> Image {
    painted(1, 0.47)
}

/// The hills at `time`, with the sun at that part of the height.
fn painted(time: u32, sun: f64) -> Image {
    let [top, foot, far, near] = TIMES[time as usize % TIMES.len()];
    let (width, height) = (f64::from(WIDTH), f64::from(HEIGHT));
    let sun = (width * 0.7, height * sun);
    let mut pixels = Vec::with_capacity(usize::from(WIDTH) * usize::from(HEIGHT) * 4);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (x, y) = (f64::from(x), f64::from(y));
            let ridge = height * 0.62 + (x / 47.0).sin() * 18.0 + (x / 19.0).sin() * 5.0;
            let bank = height * 0.80 + (x / 83.0 + 1.0).sin() * 22.0;
            let color = if y > bank {
                near
            } else if y > ridge {
                far
            } else if (x - sun.0).hypot(y - sun.1) < 24.0 {
                [0xFB, 0xF0, 0xC8]
            } else {
                let down = y / ridge;
                let mixed = |at: usize| {
                    (f64::from(top[at]) * (1.0 - down) + f64::from(foot[at]) * down) as u8
                };
                [mixed(0), mixed(1), mixed(2)]
            };
            pixels.extend([color[0], color[1], color[2], 0xFF]);
        }
    }
    Image::new(WIDTH, HEIGHT, pixels, Alpha::Straight).expect("a color for each pixel")
}
