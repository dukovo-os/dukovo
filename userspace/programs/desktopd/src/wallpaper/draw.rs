// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen's pixels from a decoded picture and its cut.
//!
//! Each axis is filtered on its own: where the picture shrinks, a screen
//! pixel is the average of the area of the picture it covers, and where it
//! grows, a blend of the two nearest pixels. The values are blended as they
//! are coded, not in linear light, as DukUI's renderer shrinks pictures.

use dukui_render::image::Image;

use super::Cut;

/// The picture's pixels that make each screen pixel along one axis.
struct Axis {
    /// For each screen pixel: the first picture pixel, and where its weights
    /// start and end. An empty range lies beside the picture.
    spans: Vec<(usize, usize, usize)>,
    weights: Vec<f32>,
}

impl Axis {
    /// `screen` pixels, over a picture of `source` pixels that lies `size`
    /// long from `start`.
    fn new(screen: u32, start: i64, size: u32, source: u16, tile: bool) -> Axis {
        let (length, count) = (i64::from(size.max(1)), usize::from(source));
        let ratio = f64::from(source) / f64::from(size.max(1));
        let mut spans = Vec::with_capacity(screen as usize);
        let mut weights = Vec::new();
        for at in 0..i64::from(screen) {
            let from = weights.len();
            let mut at = at.saturating_sub(start);
            if tile {
                at = at.rem_euclid(length);
            }
            let mut first = 0;
            if (0..length).contains(&at) {
                // Exact: a length of at most a few million.
                #[expect(clippy::cast_precision_loss, reason = "see above")]
                let at = at as f64;
                first = if ratio > 1.0 {
                    area(at * ratio, (at + 1.0) * ratio, count, &mut weights)
                } else {
                    between((at + 0.5) * ratio - 0.5, count, &mut weights)
                };
            }
            spans.push((first, from, weights.len()));
        }
        Axis { spans, weights }
    }

    fn span(&self, at: usize) -> (usize, &[f32]) {
        let (first, from, to) = self.spans[at];
        (first, &self.weights[from..to])
    }
}

/// The weights of the pixels from `start` to `end` of `count`, each by how
/// much of it lies between, and the first of them.
fn area(start: f64, end: f64, count: usize, weights: &mut Vec<f32>) -> usize {
    // Both are within the picture, so truncating is the floor.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
    let (first, last) = (start as usize, (end.ceil() as usize).min(count));
    for pixel in first..last {
        #[expect(clippy::cast_precision_loss, reason = "a side is at most 65,535")]
        let pixel = pixel as f64;
        let covered = (pixel + 1.0).min(end) - pixel.max(start);
        #[expect(clippy::cast_possible_truncation, reason = "a share of 1 fits f32")]
        weights.push((covered / (end - start)) as f32);
    }
    first
}

/// The weights of the two pixels around the place `center`, the first of
/// which is returned; past an edge it is the edge's pixel alone.
fn between(center: f64, count: usize, weights: &mut Vec<f32>) -> usize {
    let center = center.clamp(0.0, f64::from(u32::try_from(count - 1).unwrap_or(u32::MAX)));
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let first = center as usize;
    #[expect(clippy::cast_possible_truncation, reason = "a part of 1 fits f32")]
    let share = center.fract() as f32;
    weights.push(1.0 - share);
    if share > 0.0 {
        weights.push(share);
    }
    first
}

/// A screen of `width` by `height` as XRGB8888, blue first: `image` where
/// `cut` has it, over the color `ground`.
#[must_use]
pub fn draw(image: &Image, cut: Cut, width: u32, height: u32, ground: [u8; 3]) -> Vec<u8> {
    let across = Axis::new(width, cut.left, cut.width, image.width(), cut.tile);
    let down = Axis::new(height, cut.top, cut.height, image.height(), cut.tile);
    let source = image.drawn_pixels();
    let stride = usize::from(image.width()) * 4;
    let [red, green, blue] = ground.map(f32::from);
    let width = width as usize;
    let mut out = Vec::with_capacity(width * height as usize * 4);
    // One row of the screen, red, green, blue and alpha premultiplied.
    let mut row = vec![[0.0_f32; 4]; width];
    for y in 0..height as usize {
        row.fill([0.0; 4]);
        let (first_row, row_weights) = down.span(y);
        for (line, &down_weight) in row_weights.iter().enumerate() {
            let pixels = &source[(first_row + line) * stride..][..stride];
            for (x, sum) in row.iter_mut().enumerate() {
                let (first, weights) = across.span(x);
                let pixels = pixels[first * 4..].as_chunks::<4>().0;
                for (pixel, &weight) in pixels.iter().zip(weights) {
                    let weight = weight * down_weight;
                    for (total, &channel) in sum.iter_mut().zip(pixel) {
                        *total += f32::from(channel) * weight;
                    }
                }
            }
        }
        for &[r, g, b, a] in &row {
            let free = 1.0 - a / 255.0;
            // Clamped to a byte first, so the cast cannot truncate.
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let byte = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[
                byte(b + blue * free),
                byte(g + green * free),
                byte(r + red * free),
                0xff,
            ]);
        }
    }
    out
}
