// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shadows and blur (section 35.5 of the DukUI design).
//!
//! A Gaussian is drawn as three box blurs of the sizes W3C Filter Effects
//! gives, along rows and then along columns. Every pass takes the means of
//! whole sums, several pixels at a time, and rounds them as whole numbers
//! would be, so the bytes are the same on every processor and for every tile
//! cut (ADR 1029). Each pass rounds to 8 bits with an ordered dither keyed
//! to the pixel's place in its layer, so a region cut at another place gets
//! the same dither (section 36.3).

use std::vec;
use std::vec::Vec;

use vello_common::color::{AlphaColor, Srgb};

/// The 8 by 8 Bayer matrix: thresholds 0 to 63, spread so that neighbors differ most.
const BAYER: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// The ordered-dither threshold (0 to 63) of column `x` and row `y` of a layer.
pub(crate) fn threshold(x: usize, y: usize) -> u8 {
    BAYER[y % 8][x % 8]
}

/// The least deviation that blurs; below it a box of one pixel is the identity.
const LEAST_SIGMA: f64 = 0.5;

/// The widest box. A box wider than twice the largest layer sees only
/// transparent pixels beyond the layer, so a wider one changes nothing but
/// the size of its sums, which stay inside `i32` at this width.
const WIDEST_BOX: f64 = 131_072.0;

/// Blurs the alpha mask `coverage` (`width` bytes a row, `height` rows) in
/// place by a Gaussian of deviation `sigma`. Pixels beyond the mask are
/// transparent. `origin` is the place of the mask's first pixel in its layer.
pub(crate) fn blur_coverage(
    coverage: &mut [u8],
    width: u16,
    height: u16,
    sigma: f64,
    origin: (i32, i32),
) {
    blur::<1>(coverage, width, height, sigma, origin);
}

/// Writes `color` at each pixel of `coverage` (`width` bytes a row) into
/// `out` as premultiplied RGBA8: the color's opacity times the coverage,
/// rounded to 8 bits by the ordered dither of the pixel's place in its
/// layer, whose first pixel is at `origin`. `out` holds four bytes a pixel.
pub(crate) fn paint_coverage(
    coverage: &[u8],
    width: u16,
    color: AlphaColor<Srgb>,
    origin: (i32, i32),
    out: &mut [u8],
) {
    // 8.8 fixed point: a channel of 255 is 255 * 256.
    const ONE: u32 = 255 * 256;
    let fixed = |value: f32| -> u32 {
        let held = value.clamp(0.0, 1.0);
        #[expect(clippy::cast_possible_truncation, reason = "held in 0..=1, so at most ONE")]
        #[expect(clippy::cast_sign_loss, reason = "held in 0..=1")]
        let fixed = (held * ONE as f32 + 0.5) as u32;
        fixed
    };
    let [red, green, blue, alpha] = color.components;
    let held_alpha = alpha.clamp(0.0, 1.0);
    let premultiplied = [
        fixed(red.clamp(0.0, 1.0) * held_alpha),
        fixed(green.clamp(0.0, 1.0) * held_alpha),
        fixed(blue.clamp(0.0, 1.0) * held_alpha),
        fixed(held_alpha),
    ];
    let width = usize::from(width).max(1);
    let grid = Grid {
        width,
        height: coverage.len() / width,
        column: origin.0.rem_euclid(8).unsigned_abs() as usize,
        row: origin.1.rem_euclid(8).unsigned_abs() as usize,
    };
    let rows = coverage.chunks_exact(width).zip(out.chunks_exact_mut(width * 4));
    for (y, (covered_row, out_row)) in rows.enumerate() {
        let thresholds = grid.thresholds(y);
        for (x, (pixel, &covered)) in
            out_row.as_chunks_mut::<4>().0.iter_mut().zip(covered_row).enumerate()
        {
            // The floor of the product plus (2 * threshold + 1) / 128 of a
            // step: rounding by the dither, as the blur's passes round. The
            // same threshold for every channel keeps each at most alpha.
            let offset = (2 * u32::from(thresholds[(grid.column + x) % 8]) + 1) * (ONE / 128);
            for (byte, channel) in pixel.iter_mut().zip(premultiplied) {
                #[expect(clippy::cast_possible_truncation, reason = "at most 255 by construction")]
                let rounded = ((channel * u32::from(covered) + offset) / ONE) as u8;
                *byte = rounded;
            }
        }
    }
}

/// Blurs premultiplied RGBA8 `pixels` (`width` by `height`) in place by a
/// Gaussian of deviation `sigma`. Pixels beyond the layer are transparent.
/// `origin` is the place of the first pixel in its layer. Every channel
/// stays at most the alpha.
pub(crate) fn blur_pixels(
    pixels: &mut [u8],
    width: u16,
    height: u16,
    sigma: f64,
    origin: (i32, i32),
) {
    // The colors of black are zero and stay it, so only its opacity is
    // blurred: a quarter of the work for the halo behind words.
    let (black, _) = pixels.as_chunks_mut::<4>();
    if black.iter().all(|[red, green, blue, _]| red | green | blue == 0) {
        let mut opacity: Vec<u8> = black.iter().map(|pixel| pixel[3]).collect();
        blur::<1>(&mut opacity, width, height, sigma, origin);
        black.iter_mut().zip(opacity).for_each(|(pixel, opacity)| pixel[3] = opacity);
        return;
    }
    blur::<4>(pixels, width, height, sigma, origin);
}

/// The pixels' size and where they lie in their layer.
#[derive(Clone, Copy)]
struct Grid {
    width: usize,
    height: usize,
    /// The layer column of the first pixel, modulo the matrix's period.
    column: usize,
    /// The layer row of the first pixel, modulo the matrix's period.
    row: usize,
}

impl Grid {
    /// The dither thresholds of row `y`, indexed by the pixel's column modulo 8.
    fn thresholds(&self, y: usize) -> &'static [u8; 8] {
        &BAYER[(self.row + y) % 8]
    }
}

/// One box blur: the window of `size` pixels from `left` before a pixel on.
#[derive(Clone, Copy, Debug)]
struct Window {
    size: usize,
    left: usize,
}

impl Window {
    /// The index of the window's last pixel, counted from the pixel itself.
    fn reach_right(&self) -> usize {
        self.size - 1 - self.left
    }
}

/// The period of the dither along a row and along a column.
const PERIOD: usize = 8;

/// How many means are taken at once: a period of the dither in each of four
/// channels, or four in one.
const AT_ONCE: usize = 4 * PERIOD;

/// So large that an `f32` near it holds whole numbers alone: what is added to
/// it is rounded to the nearest, which its lowest bits then hold.
const WHOLE: f32 = 12_582_912.0;

/// What turns the sums of a window's pixels into means, each rounded to a
/// whole number by the ordered dither: the floor of `sum / size
/// + (2 * threshold + 1) / 128`.
///
/// It is taken as the whole number nearest to the same less a half, which a
/// processor finds for several sums at once. The two are one as long as the
/// quotient is farther from a whole number than its rounding errors reach.
/// It is a multiple of `1 / (128 * size)`, so that half of that is added to
/// keep it from every whole number, which is enough up to the largest
/// deviation that is drawn.
struct Means {
    inverse: f32,
    /// What is added at each row of the dither's period and each channel of
    /// as many pixels as fill a row of it, from the first pixel on.
    offsets: [[f32; AT_ONCE]; PERIOD],
}

impl Means {
    /// The means of `window` over the pixels of `grid`, of `N` channels.
    fn new<const N: usize>(window: &Window, grid: &Grid) -> Means {
        #[expect(clippy::cast_precision_loss, reason = "a window's size is a small whole number")]
        let size = window.size as f32;
        let never_whole = 1.0 / (256.0 * size);
        let offsets = std::array::from_fn(|y| {
            let thresholds = grid.thresholds(y);
            std::array::from_fn(|at| {
                let threshold = f32::from(thresholds[(grid.column + at / N) % PERIOD]);
                (2.0 * threshold + 1.0) / 128.0 - 0.5 + never_whole
            })
        });
        Means { inverse: 1.0 / size, offsets }
    }

    /// Writes the mean of each of `sums`, those of row `y`, into `out`.
    fn write(&self, y: usize, sums: &[i32], out: &mut [u8]) {
        let offsets = &self.offsets[y % PERIOD];
        let mean = |sum: i32, offset: f32| {
            #[expect(clippy::cast_precision_loss, reason = "a sum of bytes is a small number")]
            let quotient = sum as f32 * self.inverse + offset;
            #[expect(clippy::cast_possible_truncation, reason = "the mean of bytes is a byte")]
            let mean = (quotient + WHOLE).to_bits() as u8;
            mean
        };
        let (many, rest) = out.as_chunks_mut::<AT_ONCE>();
        let (sums, rest_of_sums) = sums.as_chunks::<AT_ONCE>();
        for (out, sums) in many.iter_mut().zip(sums) {
            for ((out, &sum), &offset) in out.iter_mut().zip(sums).zip(offsets) {
                *out = mean(sum, offset);
            }
        }
        for ((out, &sum), &offset) in rest.iter_mut().zip(rest_of_sums).zip(offsets) {
            *out = mean(sum, offset);
        }
    }
}

/// The three windows of W3C Filter Effects' box blur for `sigma`, or none
/// where the box is one pixel and changes nothing.
fn windows(sigma: f64) -> Vec<Window> {
    // The specification's d = floor(sigma * 3 * sqrt(2 * pi) / 4 + 0.5).
    let scale = 3.0 * (2.0 * core::f64::consts::PI).sqrt() / 4.0;
    #[expect(clippy::cast_possible_truncation, reason = "clamped to WIDEST_BOX first")]
    #[expect(clippy::cast_sign_loss, reason = "sigma is at least LEAST_SIGMA")]
    let size = (sigma * scale + 0.5).floor().min(WIDEST_BOX) as usize;
    if size <= 1 {
        return Vec::new();
    }
    if size % 2 == 1 {
        return vec![Window { size, left: (size - 1) / 2 }; 3];
    }
    // An even box has no center pixel: two of them lean left and right of
    // the pixel, and a box one wider than them is centered on it.
    vec![
        Window { size, left: size / 2 },
        Window { size, left: size / 2 - 1 },
        Window { size: size + 1, left: size / 2 },
    ]
}

fn blur<const N: usize>(data: &mut [u8], width: u16, height: u16, sigma: f64, origin: (i32, i32)) {
    let (width, height) = (usize::from(width), usize::from(height));
    debug_assert_eq!(data.len(), width * height * N, "the buffer is as large as its size says");
    if sigma.is_nan() || sigma < LEAST_SIGMA || width == 0 || height == 0 {
        return;
    }
    let windows = windows(sigma);
    if windows.is_empty() {
        return;
    }
    const { assert!(AT_ONCE.is_multiple_of(N * PERIOD), "the dither goes on from chunk to chunk") };
    let grid = Grid {
        width,
        height,
        column: origin.0.rem_euclid(8).unsigned_abs() as usize,
        row: origin.1.rem_euclid(8).unsigned_abs() as usize,
    };
    let mut scratch = vec![0u8; data.len()];
    let mut sums = vec![0i32; width * N];
    let mut running = Vec::new();
    // Each pass reads one buffer and writes the other. Six passes leave the
    // result in `data`, where it began.
    let (mut from, mut to) = (&mut *data, scratch.as_mut_slice());
    let boxes: Vec<(Window, Means)> =
        windows.into_iter().map(|window| (window, Means::new::<N>(&window, &grid))).collect();
    for boxed in &boxes {
        blur_rows::<N>(from, to, &grid, boxed, (&mut sums, &mut running));
        core::mem::swap(&mut from, &mut to);
    }
    for boxed in &boxes {
        blur_columns::<N>(from, to, &grid, boxed, &mut sums);
        core::mem::swap(&mut from, &mut to);
    }
}

/// Blurs each row of `source` into `out` by one box. A sum is what the pixels
/// up to the window's end come to, less what those before it do.
fn blur_rows<const N: usize>(
    source: &[u8],
    out: &mut [u8],
    grid: &Grid,
    (window, means): &(Window, Means),
    (sums, running): (&mut [i32], &mut Vec<i32>),
) {
    let row_len = grid.width * N;
    running.resize(row_len + window.size * N, 0);
    let rows = source.chunks_exact(row_len).zip(out.chunks_exact_mut(row_len));
    for (y, (from, to)) in rows.enumerate() {
        // Most rows around words are empty, and stay it.
        if from.iter().fold(0, |any, byte| any | byte) == 0 {
            to.fill(0);
            continue;
        }
        // The sums of the row's pixels up to each, with none before the row
        // and all of them after it as far as the window reaches out of it.
        let mut sum = [0i32; N];
        let (before, up_to) = running.as_chunks_mut::<N>().0.split_at_mut(window.left + 1);
        before.fill(sum);
        let (up_to, after) = up_to.split_at_mut(grid.width);
        for (up_to, pixel) in up_to.iter_mut().zip(from.as_chunks::<N>().0) {
            for (total, &value) in sum.iter_mut().zip(pixel) {
                *total += i32::from(value);
            }
            *up_to = sum;
        }
        after.fill(sum);
        let ends = &running[window.size * N..];
        for ((sum, end), before) in sums.iter_mut().zip(ends).zip(&*running) {
            *sum = end - before;
        }
        means.write(y, sums, to);
    }
}

/// Blurs each column of `source` into `out` by one box, a row at a time
/// with one running sum for each column.
fn blur_columns<const N: usize>(
    source: &[u8],
    out: &mut [u8],
    grid: &Grid,
    (window, means): &(Window, Means),
    sums: &mut [i32],
) {
    let row_len = grid.width * N;
    let row_of = |y: usize| &source[y * row_len..(y + 1) * row_len];
    sums.fill(0);
    for y in 0..(window.reach_right() + 1).min(grid.height) {
        add(sums, row_of(y));
    }
    for (y, to) in out.chunks_exact_mut(row_len).enumerate() {
        means.write(y, sums, to);
        let entering = y + 1 + window.reach_right();
        if entering < grid.height {
            add(sums, row_of(entering));
        }
        if let Some(leaving) = y.checked_sub(window.left) {
            remove(sums, row_of(leaving));
        }
    }
}

fn add(sums: &mut [i32], bytes: &[u8]) {
    for (total, &value) in sums.iter_mut().zip(bytes) {
        *total += i32::from(value);
    }
}

fn remove(sums: &mut [i32], bytes: &[u8]) {
    for (total, &value) in sums.iter_mut().zip(bytes) {
        *total -= i32::from(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mask of `side` by `side` with a one-pixel dot of 255 at its middle.
    fn dot(side: u16) -> Vec<u8> {
        let mut mask = vec![0u8; usize::from(side) * usize::from(side)];
        mask[usize::from(side / 2) * usize::from(side) + usize::from(side / 2)] = 255;
        mask
    }

    fn total(mask: &[u8]) -> u32 {
        mask.iter().map(|&byte| u32::from(byte)).sum()
    }

    fn square(side: u16) -> Vec<u8> {
        let mut mask = vec![0u8; usize::from(side) * usize::from(side)];
        let side = usize::from(side);
        for y in side / 4..side - side / 4 {
            for x in side / 4..side - side / 4 {
                mask[y * side + x] = 255;
            }
        }
        mask
    }

    #[test]
    fn a_mean_is_the_floor_that_whole_numbers_give() {
        // The least windows, and the widest that a deviation gives which is
        // drawn, whose quotients are the nearest to whole numbers.
        let widest = windows(crate::scene::LARGEST_SIGMA)[2].size;
        for size in [2, 3, 6, 7, 33, widest - 1, widest] {
            let sums: Vec<i32> = (0..=i32::try_from(255 * size).unwrap()).collect();
            let mut means = vec![0; sums.len()];
            let grid = Grid { width: sums.len(), height: 8, column: 3, row: 0 };
            let of_window = Means::new::<1>(&Window { size, left: 0 }, &grid);
            for y in 0..8 {
                of_window.write(y, &sums, &mut means);
                for (x, (&sum, &mean)) in sums.iter().zip(&means).enumerate() {
                    let threshold = usize::from(threshold(x + 3, y));
                    let parts = usize::try_from(sum).unwrap() * 128 + (2 * threshold + 1) * size;
                    assert_eq!(usize::from(mean), parts / (128 * size), "{sum} of {size}");
                }
            }
        }
    }

    #[test]
    fn a_blur_is_three_boxes_along_rows_and_then_along_columns() {
        let (width, height) = (45_usize, 23_usize);
        let mut mask: Vec<u8> = (0..width * height).map(|at| (at * 73 % 256) as u8).collect();
        mask[4 * width..9 * width].fill(0);
        let mut wanted = mask.clone();
        for along_columns in [false, true] {
            for window in windows(3.0) {
                let from = wanted.clone();
                for (at, out) in wanted.iter_mut().enumerate() {
                    let (x, y) = (at % width, at / width);
                    let (place, length) = if along_columns { (y, height) } else { (x, width) };
                    let covered = (place + window.size).saturating_sub(window.left);
                    let sum: usize = (0..length)
                        .filter(|&other| other + window.left >= place && other < covered)
                        .map(
                            |other| {
                                if along_columns { other * width + x } else { y * width + other }
                            },
                        )
                        .map(|other| usize::from(from[other]))
                        .sum();
                    let threshold = usize::from(threshold(x + 5, y + 6));
                    let parts = sum * 128 + (2 * threshold + 1) * window.size;
                    *out = (parts / (128 * window.size)) as u8;
                }
            }
        }
        blur_coverage(&mut mask, 45, 23, 3.0, (-3, 14));
        assert!(mask == wanted);
    }

    #[test]
    fn a_deviation_below_a_half_changes_nothing() {
        let mut mask = square(40);
        let before = mask.clone();
        for sigma in [0.0, 0.49, -3.0, f64::NAN] {
            blur_coverage(&mut mask, 40, 40, sigma, (0, 0));
            assert_eq!(mask, before, "sigma {sigma}");
        }
    }

    #[test]
    fn a_symmetric_input_stays_symmetric_to_the_dither() {
        let side = 61usize;
        for sigma in [2.7, 3.0] {
            let mut mask = square(61);
            blur_coverage(&mut mask, 61, 61, sigma, (0, 0));
            assert!(mask.iter().any(|&byte| byte != 0 && byte != 255));
            for y in 0..side {
                for x in 0..side {
                    let at = mask[y * side + x];
                    // The square's quarter margin is symmetric about the middle column and row.
                    let across = mask[y * side + (side - 1 - x)];
                    let down = mask[(side - 1 - y) * side + x];
                    assert!(
                        at.abs_diff(across) <= 4,
                        "sigma {sigma} ({x}, {y}): {at} and {across}"
                    );
                    assert!(at.abs_diff(down) <= 4, "sigma {sigma} ({x}, {y}): {at} and {down}");
                }
            }
        }
    }

    #[test]
    fn the_total_coverage_is_kept_within_rounding() {
        for sigma in [0.6, 1.0, 2.5, 4.0, 8.0] {
            let mut mask = square(120);
            let before = total(&mask);
            blur_coverage(&mut mask, 120, 120, sigma, (0, 0));
            let after = total(&mask);
            let rounding = 120 * 120 / 2;
            assert!(before.abs_diff(after) <= rounding, "sigma {sigma}: {before} to {after}");
        }
    }

    #[test]
    fn a_dot_spreads_to_about_three_deviations_and_no_further() {
        for sigma in [1.0, 2.0, 4.0, 8.0] {
            let side = 101u16;
            let mut mask = dot(side);
            // A one-pixel dot of 255 falls under 1 once spread over a box's area,
            // so the edge of what is seen lies inside three deviations.
            blur_coverage(&mut mask, side, side, sigma, (0, 0));
            let middle = i32::from(side / 2);
            let reach = (3.0 * sigma).ceil() as i32 + 1;
            let mut farthest = 0;
            for y in 0..i32::from(side) {
                for x in 0..i32::from(side) {
                    if mask[(y * i32::from(side) + x) as usize] != 0 {
                        farthest = farthest.max((x - middle).abs()).max((y - middle).abs());
                    }
                }
            }
            assert!(farthest <= reach, "sigma {sigma}: reached {farthest} of {reach}");
            assert!(farthest * 2 >= reach - 1, "sigma {sigma}: spread only {farthest}");
        }
    }

    #[test]
    fn black_is_blurred_by_its_opacity_as_every_color_is_by_its_channels() {
        for sigma in [0.4, 1.5, 3.0, 4.2] {
            let mut pixels = vec![0_u8; 48 * 40 * 4];
            for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel[3] = if at % 7 < 3 && at / 48 % 9 < 5 { (at * 31 % 256) as u8 } else { 0 };
            }
            let mut by_channels = pixels.clone();
            blur::<4>(&mut by_channels, 48, 40, sigma, (3, -5));
            blur_pixels(&mut pixels, 48, 40, sigma, (3, -5));
            assert!(pixels == by_channels, "sigma {sigma}");
        }
    }

    #[test]
    fn a_blurred_mask_has_no_wrap_at_its_edges() {
        let side = 40usize;
        let mut mask = vec![0u8; side * side];
        for y in 0..side {
            mask[y * side + side - 1] = 255;
        }
        blur_coverage(&mut mask, 40, 40, 3.0, (0, 0));
        for y in 0..side {
            assert_eq!(mask[y * side], 0, "row {y} left edge");
        }
    }

    #[test]
    fn an_opaque_mask_loses_only_its_edges_to_transparency() {
        let mut mask = vec![255u8; 50 * 50];
        blur_coverage(&mut mask, 50, 50, 2.0, (0, 0));
        assert_eq!(mask[25 * 50 + 25], 255);
        assert!(mask[0] < 128);
    }

    #[test]
    fn pixels_keep_each_channel_at_most_the_alpha() {
        let (width, height) = (47u16, 31u16);
        let mut pixels = Vec::new();
        for y in 0..u32::from(height) {
            for x in 0..u32::from(width) {
                let alpha = ((x * 37 + y * 11) % 256) as u8;
                let channel = |seed: u32| (((x * seed + y * 3) % 256) as u8).min(alpha);
                pixels.extend_from_slice(&[channel(5), channel(9), channel(13), alpha]);
            }
        }
        for sigma in [0.6, 1.5, 3.0, 7.5] {
            let mut blurred = pixels.clone();
            blur_pixels(&mut blurred, width, height, sigma, (3, 5));
            for pixel in blurred.as_chunks::<4>().0 {
                assert!(pixel[..3].iter().all(|&c| c <= pixel[3]), "sigma {sigma}: {pixel:?}");
            }
        }
    }

    #[test]
    fn a_region_cut_at_a_period_of_the_dither_gives_the_same_bytes() {
        let side = 40u16;
        let mut at_origin = square(side);
        let mut at_period = at_origin.clone();
        blur_coverage(&mut at_origin, side, side, 3.0, (0, 0));
        blur_coverage(&mut at_period, side, side, 3.0, (8, 8));
        assert_eq!(at_origin, at_period);
        let mut negative = square(side);
        blur_coverage(&mut negative, side, side, 3.0, (-16, 24));
        assert_eq!(at_origin, negative);
    }

    #[test]
    fn a_region_cut_elsewhere_differs_only_by_the_dither() {
        let side = 40u16;
        let mut at_origin = square(side);
        let mut shifted = at_origin.clone();
        blur_coverage(&mut at_origin, side, side, 3.0, (0, 0));
        blur_coverage(&mut shifted, side, side, 3.0, (3, 5));
        assert_ne!(at_origin, shifted, "the dither follows the place");
        for (a, b) in at_origin.iter().zip(&shifted) {
            assert!(a.abs_diff(*b) <= 6, "{a} against {b}");
        }
    }

    #[test]
    fn a_mask_painted_in_a_color_multiplies_opacity_and_coverage() {
        let color = AlphaColor::<Srgb>::new([1.0, 0.5, 0.0, 0.5]);
        let coverage = [0u8, 255, 128];
        let mut out = [9u8; 12];
        paint_coverage(&coverage, 3, color, (0, 0), &mut out);
        assert_eq!(out[..4], [0, 0, 0, 0]);
        assert_eq!(out[4..8], [128, 64, 0, 128]);
        assert_eq!(out[8..12], [64, 32, 0, 64]);
    }
}
