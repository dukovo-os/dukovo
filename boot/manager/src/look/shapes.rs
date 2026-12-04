// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the look draws with: rounded boxes with smooth edges, and masks.
//!
//! A box's edge is anti-aliased by counting, in each pixel that the edge
//! crosses, how many of 8 by 8 points inside it lie in the shape, so a
//! corner or a border 1.5 pixels wide has the coverage a browser gives it
//! and no stairs. Lengths here are in sixteenths of a pixel where a shape
//! may stand between pixels.

use core::ops::Range;

use radix_look::{Mask, Rgb, color};

/// How many parts of a pixel a length is counted in.
pub const SUB: i32 = 16;

/// The sample points a pixel's edge coverage is counted from, a side.
const SAMPLES: i32 = 8;

/// A rounded rectangle, in sixteenths of a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outline {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    radius: i32,
}

impl Outline {
    /// The rectangle of `width` by `height` pixels with its corner at `x`,
    /// `y`, whose corners are arcs of `radius` pixels.
    pub fn of_pixels(x: i32, y: i32, width: i32, height: i32, radius: i32) -> Outline {
        Outline::new(x * SUB, y * SUB, (x + width) * SUB, (y + height) * SUB, radius * SUB)
    }

    /// The rectangle from `left`, `top` to before `right`, `bottom`.
    pub fn new(left: i32, top: i32, right: i32, bottom: i32, radius: i32) -> Outline {
        Outline { left, top, right, bottom, radius }
    }

    /// The same shape `by` inside its edge, as the inside of a border that
    /// wide: its corners are `by` less round.
    pub fn inset(self, by: i32) -> Outline {
        Outline {
            left: self.left + by,
            top: self.top + by,
            right: self.right - by,
            bottom: self.bottom - by,
            radius: (self.radius - by).max(0),
        }
    }

    /// Whether the point `x`, `y` is in the shape.
    fn contains(&self, x: i32, y: i32) -> bool {
        if x < self.left || x >= self.right || y < self.top || y >= self.bottom {
            return false;
        }
        // How far the point is past the centers of the corner arcs, which
        // is nothing along a straight edge.
        let across = (self.left + self.radius - x).max(x - (self.right - self.radius)).max(0);
        let down = (self.top + self.radius - y).max(y - (self.bottom - self.radius)).max(0);
        across * across + down * down <= self.radius * self.radius
    }

    /// How many of the 64 points of the pixel at `column`, `row` are in
    /// the shape.
    fn samples(&self, column: i32, row: i32) -> u32 {
        let (x, y) = (column * SUB, row * SUB);
        let last = SUB - 1;
        // The shape is convex: a pixel whose four corners are in it is.
        if [(0, 0), (last, 0), (0, last), (last, last)]
            .iter()
            .all(|&(dx, dy)| self.contains(x + dx, y + dy))
        {
            return 64;
        }
        let mut inside = 0;
        for down in 0..SAMPLES {
            for across in 0..SAMPLES {
                let step = SUB / SAMPLES;
                if self.contains(x + step * across + step / 2, y + step * down + step / 2) {
                    inside += 1;
                }
            }
        }
        inside
    }

    /// The pixels the shape touches, as columns and rows.
    fn pixels(&self) -> (Range<i32>, Range<i32>) {
        let up = |sixteenths: i32| (sixteenths + SUB - 1).div_euclid(SUB);
        (self.left.div_euclid(SUB)..up(self.right), self.top.div_euclid(SUB)..up(self.bottom))
    }
}

/// A box's border.
#[derive(Clone, Copy, Debug)]
pub struct Border {
    /// The color.
    pub color: Rgb,
    /// How much of it shows, of 255.
    pub alpha: u8,
    /// How thick it is, in sixteenths of a pixel.
    pub width: i32,
    /// Whether it is dashes as long as three times its width, as far
    /// apart.
    pub dashed: bool,
}

/// The picture the look draws on: one `0x00RRGGBB` pixel to a `u32`.
pub struct Canvas<'a> {
    width: usize,
    pixels: &'a mut [u32],
}

fn pack([red, green, blue]: Rgb) -> u32 {
    u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
}

fn unpack(pixel: u32) -> Rgb {
    [(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8]
}

/// `alpha` of 255 with `inside` of 64 points of the pixel in the shape.
fn covered(alpha: u8, inside: u32) -> u8 {
    ((u32::from(alpha) * inside + 32) / 64) as u8
}

impl<'a> Canvas<'a> {
    /// A canvas `width` pixels wide over `pixels`, whose length is a
    /// whole number of rows.
    pub fn new(pixels: &'a mut [u32], width: usize) -> Canvas<'a> {
        Canvas { width, pixels }
    }

    /// The width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// The height in pixels.
    pub fn height(&self) -> usize {
        self.pixels.len() / self.width.max(1)
    }

    /// Every pixel `color`.
    pub fn fill(&mut self, color: Rgb) {
        self.pixels.fill(pack(color));
    }

    /// Row `y` set pixel by pixel to what `color` gives for its column.
    pub fn set_row(&mut self, y: usize, mut color: impl FnMut(usize) -> Rgb) {
        let Some(row) = self.pixels.chunks_exact_mut(self.width).nth(y) else { return };
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = pack(color(x));
        }
    }

    /// The pixel at `x`, `y` with `color` laid over it, `alpha` of 255 of
    /// it showing; nothing for a place off the canvas.
    pub fn put(&mut self, x: i32, y: i32, color: Rgb, alpha: u8) {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else { return };
        if alpha == 0 || x >= self.width {
            return;
        }
        let Some(pixel) = self.pixels.get_mut(y * self.width + x) else { return };
        *pixel = pack(color::blend(unpack(*pixel), color, alpha));
    }

    /// A rectangle of `color`, from `x`, `y`.
    pub fn rectangle(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgb) {
        for row in y..y + height {
            for column in x..x + width {
                self.put(column, row, color, 255);
            }
        }
    }

    /// `mask` in `color` with its corner at `x`, `y`, only in `columns`.
    pub fn mask(&mut self, mask: &Mask<'_>, x: i32, y: i32, color: Rgb, columns: &Range<i32>) {
        for row in 0..mask.height() {
            let y = y + row as i32;
            mask.row(row, |column, alpha| {
                let x = x + column as i32;
                if columns.contains(&x) {
                    self.put(x, y, color, alpha);
                }
            });
        }
    }

    /// The shape `outline` with `fill` (a color and how much of it
    /// shows) inside it and `border` along its edge, which lies inside the
    /// shape.
    pub fn boxed(&mut self, outline: Outline, fill: Option<(Rgb, u8)>, border: Option<Border>) {
        let inner = border.map(|border| outline.inset(border.width));
        let (columns, rows) = outline.pixels();
        for row in rows {
            for column in columns.clone() {
                let outer = outline.samples(column, row);
                if outer == 0 {
                    continue;
                }
                if let Some((color, alpha)) = fill {
                    self.put(column, row, color, covered(alpha, outer));
                }
                let (Some(border), Some(inner)) = (border, inner) else { continue };
                if border.dashed && !on_dash(&outline, &border, column, row) {
                    continue;
                }
                let ring = outer - inner.samples(column, row);
                self.put(column, row, border.color, covered(border.alpha, ring));
            }
        }
    }
}

/// Whether the pixel at `column`, `row` of a dashed border is in a dash:
/// along the top and bottom by its column, along the sides by its row.
fn on_dash(outline: &Outline, border: &Border, column: i32, row: i32) -> bool {
    let (x, y) = (column * SUB, row * SUB);
    let across = y < outline.top + border.width || y + SUB > outline.bottom - border.width;
    let along = if across { x + SUB / 2 - outline.left } else { y + SUB / 2 - outline.top };
    along.rem_euclid(6 * border.width) < 3 * border.width
}
