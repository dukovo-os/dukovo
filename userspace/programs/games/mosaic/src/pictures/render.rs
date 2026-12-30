// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the small tiles. Each takes the middle of four places of the
//! picture within it, so that edges soften, and is made a shade lighter or
//! darker by the cut. Whole numbers only.

use dukui::Random;

use super::read::{Paint, Picture, Shape};
use crate::rules::Grid;

/// An sRGB color.
pub type Rgb = [u8; 3];

/// Steps to a unit of the canvas.
const FINE: i64 = 64;
/// The canvas's middle, and the side of the square that holds the subject.
const MIDDLE: (i64, i64) = (96, 48);
const SUBJECT: i64 = 96;
/// How much lighter or darker the cut makes a small tile at most.
const SHADE: i16 = 7;

/// The ground of an open tile and the colors of the numbers 1 to 8 in one
/// scheme. The picture shows through the ground so faintly that each number
/// stays at least 7 to 1 against it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade {
    /// What an open tile is painted with where no picture is.
    pub ground: Rgb,
    /// For 1 to 8.
    pub numbers: [Rgb; 8],
}

impl Shade {
    /// A small tile of color `tile` under an open tile of the board: the
    /// ground, with a fifth of the tile through it.
    #[must_use]
    pub fn under(&self, tile: Rgb) -> Rgb {
        std::array::from_fn(|at| {
            // A mean of two bytes is a byte.
            ((u16::from(self.ground[at]) * 4 + u16::from(tile[at]) + 2) / 5) as u8
        })
    }
}

/// The dark scheme.
pub const DARK: Shade = Shade {
    ground: [5, 12, 21],
    numbers: [
        [168, 214, 255],
        [164, 242, 159],
        [255, 190, 174],
        [220, 198, 255],
        [255, 208, 138],
        [150, 239, 232],
        [255, 255, 255],
        [255, 196, 224],
    ],
};

/// The light scheme.
pub const LIGHT: Shade = Shade {
    ground: [247, 249, 250],
    numbers: [
        [6, 48, 96],
        [11, 58, 11],
        [106, 16, 12],
        [58, 24, 106],
        [72, 36, 0],
        [4, 51, 47],
        [17, 17, 17],
        [96, 16, 64],
    ],
};

/// The color of each small tile of `picture` on a board of `grid`, three by
/// three to each of its tiles, row by row. The same picture, cut and board
/// give the same colors.
#[must_use]
pub fn render(picture: &Picture, cut: u32, grid: Grid) -> Vec<Rgb> {
    let (across, down) = (i64::from(grid.columns) * 3, i64::from(grid.rows) * 3);
    // A small tile is this many fine steps wide and high, so that the
    // subject's square fits.
    let side = SUBJECT * FINE / across.min(down).max(1);
    let left = MIDDLE.0 * FINE - across * side / 2;
    let top = MIDDLE.1 * FINE - down * side / 2;
    let mut random = Random::from_seed(u64::from(cut));
    let mut tiles = Vec::new();
    for row in 0..down {
        for column in 0..across {
            let mut sum = [0u16; 3];
            for (u, v) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                let x = left + column * side + side * u / 4;
                let y = top + row * side + side * v / 4;
                for (sum, part) in sum.iter_mut().zip(color_at(picture, x, y)) {
                    *sum += u16::from(part);
                }
            }
            // At most twice SHADE and 1.
            let shade = random.below(2 * u32::from(SHADE.unsigned_abs()) + 1) as i16 - SHADE;
            tiles.push(sum.map(|sum| ((sum / 4) as i16 + shade).clamp(0, 255) as u8));
        }
    }
    tiles
}

/// The picture's color at a place in fine steps.
fn color_at(picture: &Picture, x: i64, y: i64) -> Rgb {
    let mut color = [0; 3];
    for shape in &picture.shapes {
        let paint = match shape {
            Shape::Sky(stops) => {
                color = sky(stops, y);
                continue;
            }
            Shape::Rect(paint, [left, top, width, height]) => {
                let inside = (fine(*left)..fine(left + width)).contains(&x)
                    && (fine(*top)..fine(top + height)).contains(&y);
                inside.then_some(paint)
            }
            Shape::Disc(paint, [cx, cy, radius]) => {
                near(x - fine(*cx), y - fine(*cy), fine(*radius)).then_some(paint)
            }
            Shape::Oval(paint, [cx, cy, across, down]) => {
                let (dx, dy) = (i128::from(x - fine(*cx)), i128::from(y - fine(*cy)));
                let (a, b) = (i128::from(fine(*across)), i128::from(fine(*down)));
                (dx * dx * b * b + dy * dy * a * a <= a * a * b * b).then_some(paint)
            }
            Shape::Poly(paint, corners) => within(corners, x, y).then_some(paint),
            Shape::Line(paint, width, places) => places
                .windows(2)
                .any(|pair| beside(pair[0], pair[1], fine(*width) / 2, x, y))
                .then_some(paint),
        };
        if let Some(&Paint { color: over, cover }) = paint {
            color = mix(color, over, i64::from(cover), 255);
        }
    }
    color
}

fn fine(place: i32) -> i64 {
    i64::from(place) * FINE
}

/// The color `part` of `whole` of the way from `a` to `b`.
fn mix(a: Rgb, b: Rgb, part: i64, whole: i64) -> Rgb {
    std::array::from_fn(|at| {
        // Between two bytes.
        ((i64::from(a[at]) * (whole - part) + i64::from(b[at]) * part) / whole) as u8
    })
}

fn sky(stops: &[(i32, Rgb)], y: i64) -> Rgb {
    let below = stops.iter().position(|&(height, _)| y < fine(height));
    match below {
        Some(0) => stops[0].1,
        Some(at) => {
            let ((from, a), (to, b)) = (stops[at - 1], stops[at]);
            mix(a, b, y - fine(from), fine(to) - fine(from))
        }
        None => stops.last().map_or([0; 3], |stop| stop.1),
    }
}

fn near(dx: i64, dy: i64, radius: i64) -> bool {
    dx * dx + dy * dy <= radius * radius
}

/// Whether a ray to the right from the place crosses the edges an odd number
/// of times.
fn within(corners: &[(i32, i32)], x: i64, y: i64) -> bool {
    let mut inside = false;
    let mut last = corners.last().copied().unwrap_or_default();
    for &corner in corners {
        let (ax, ay) = (fine(last.0), fine(last.1));
        let (bx, by) = (fine(corner.0), fine(corner.1));
        if (ay > y) != (by > y) {
            // x < ax + (y - ay) * (bx - ax) / (by - ay), without dividing.
            let (left, right) = ((x - ax) * (by - ay), (y - ay) * (bx - ax));
            if (by > ay && left < right) || (by < ay && left > right) {
                inside = !inside;
            }
        }
        last = corner;
    }
    inside
}

/// Whether the place is within `half` of the line from `a` to `b`.
fn beside(a: (i32, i32), b: (i32, i32), half: i64, x: i64, y: i64) -> bool {
    let (dx, dy) = (fine(b.0) - fine(a.0), fine(b.1) - fine(a.1));
    let (px, py) = (x - fine(a.0), y - fine(a.1));
    let along = px * dx + py * dy;
    let length = dx * dx + dy * dy;
    if along <= 0 {
        near(px, py, half)
    } else if along >= length {
        near(px - dx, py - dy, half)
    } else {
        let off = i128::from(px * dy - py * dx);
        off * off <= i128::from(half * half) * i128::from(length)
    }
}
