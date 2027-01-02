// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Laying sprites straight onto the pixels drawn so far, with no renderer
//! between: a game shows a hundred of them a frame.
//!
//! Each pixel is sampled at its middle, between the four of the sprite's
//! that lie around it. Where it samples is a whole number of steps from the
//! corner of the sprite's bounds, in fixed point, and all arithmetic is on
//! whole numbers: a pixel is the same whichever part of the scene is drawn,
//! and on every processor.

use std::ops::Range;

use vello_common::fearless_simd::{Level, Simd as _, dispatch};
use vello_common::kurbo::Affine;

use super::lay::one_over;
use crate::scene::{Bounds, Posed};
use crate::sprite::Texels;

/// One of a sprite's pixels, in the fixed point its places are kept in.
const ONE: i64 = 1 << 32;

/// Half of the smallest step between two pixels that sampling tells apart,
/// 1/256: a place within it of a pixel's middle is on the pixel.
const HALF_STEP: i64 = ONE >> 9;

/// Every other byte of a pixel.
const EVEN: u32 = 0x00ff_00ff;

/// What multiplies a channel that stays as it is.
const WHOLE: u16 = 256;

/// Whether `posed` hides everything beneath it in `area`, in the scene's
/// pixels, as a backdrop does.
pub(super) fn covers(posed: &Posed, area: Bounds, level: Level) -> bool {
    let [a, b, c, d, right, down] = posed.to_scene.as_coeffs();
    let moved = (a, b, c, d) == (1.0, 0.0, 0.0, 1.0);
    // As near as sampling takes for the pixel itself: places in logical pixels
    // come back from a scale of 1.1 with the last bits off.
    let on_pixel = |place: f64| (place - place.round()).abs() * (ONE as f64) < HALF_STEP as f64;
    let whole = moved && on_pixel(right) && on_pixel(down);
    let (right, down) = (right.round(), down.round());
    let opaque = || posed.sprite.texels(0, level).is_some_and(|texels| texels.opaque);
    if !whole || posed.light || posed.factors != [WHOLE; 4] || !opaque() {
        return false;
    }
    let (width, height) = posed.sprite.pixels();
    let holds = |from: f64, length: u16, start: i32, end: i32| {
        from <= f64::from(start) && f64::from(end) <= from + f64::from(length)
    };
    holds(right, width, area.x0, area.x1) && holds(down, height, area.y0, area.y1)
}

/// Lays `posed`, whose pixels can touch `bounds`, over those of `clip`.
/// `pixels` has the rows of `area`, which holds `clip`, one after another.
/// All three are in the scene's pixels.
pub(super) fn lay(
    (posed, bounds): (&Posed, Bounds),
    clip: Bounds,
    (area, pixels): (Bounds, &mut [[u8; 4]]),
    level: Level,
) {
    let shown = clip.intersect(bounds).intersect(area);
    let (whole, halvings) = (posed.whole(), posed.halvings());
    let (Some(texels), Some(walk)) =
        (posed.sprite.texels(halvings, level), Walk::over(posed.to_scene, whole, halvings))
    else {
        return;
    };
    if shown.is_empty() {
        return;
    }
    let index = |at: i32| usize::try_from(at).unwrap_or(0);
    let columns = index(shown.x0 - area.x0)..index(shown.x1 - area.x0);
    let rows = pixels.chunks_exact_mut(index(area.x1 - area.x0));
    let rows = rows.skip(index(shown.y0 - area.y0)).zip(shown.y0..shown.y1);
    let from = (shown.x0 - whole.x0, shown.y0 - whole.y0);
    let across = columns.len();
    let rows = rows.map(|(row, _)| &mut row[columns.clone()]);
    let tinted = posed.factors != [WHOLE; 4];
    dispatch!(level, simd => simd.vectorize(
        #[inline(always)]
        || match (tinted, posed.light) {
            (false, false) => lay_rows::<false, false>(rows, texels, (walk, from, across), posed.factors),
            (true, false) => lay_rows::<true, false>(rows, texels, (walk, from, across), posed.factors),
            (false, true) => lay_rows::<false, true>(rows, texels, (walk, from, across), posed.factors),
            (true, true) => lay_rows::<true, true>(rows, texels, (walk, from, across), posed.factors),
        }
    ));
}

/// Where the scene's pixels sample a sprite's, in fixed point: from the one
/// at the corner of its bounds, by a step for each pixel across and down.
#[derive(Clone, Copy, Debug)]
struct Walk {
    from: (i64, i64),
    across: (i64, i64),
    down: (i64, i64),
}

impl Walk {
    /// The walk over the pixels from the corner of `bounds`, for a sprite
    /// that `to_scene` places and whose pixels are halved `halvings` times.
    /// None where the sprite is squeezed flat.
    fn over(to_scene: Affine, bounds: Bounds, halvings: usize) -> Option<Walk> {
        let turned = to_scene.determinant();
        if turned == 0.0 || !turned.is_finite() {
            return None;
        }
        let shrink = 1.0 / f64::from(1_u16 << halvings);
        let [a, b, c, d, e, f] = to_scene.inverse().as_coeffs().map(|part| part * shrink);
        let (x, y) = (f64::from(bounds.x0) + 0.5, f64::from(bounds.y0) + 0.5);
        // The ring of clear pixels moves the sprite's own by one, and a
        // sample lies between the middles of the pixels around it.
        let place = |at: f64| at + 1.0 - 0.5;
        Some(Walk {
            from: (
                fixed(place(a * x + c * y + e)) + HALF_STEP,
                fixed(place(b * x + d * y + f)) + HALF_STEP,
            ),
            across: (fixed(a), fixed(b)),
            down: (fixed(c), fixed(d)),
        })
    }

    /// The samples of the row `down` pixels from the corner, from the pixel
    /// `across` from it on.
    fn line(&self, across: i32, down: i32) -> Line {
        let at = |from: i64, across_by: i64, down_by: i64| {
            from.saturating_add(across_by.saturating_mul(across.into()))
                .saturating_add(down_by.saturating_mul(down.into()))
        };
        Line {
            at: (
                at(self.from.0, self.across.0, self.down.0),
                at(self.from.1, self.across.1, self.down.1),
            ),
            step: self.across,
        }
    }
}

/// The samples of a row: where the first is, and how far to the next.
#[derive(Clone, Copy, Debug)]
struct Line {
    at: (i64, i64),
    step: (i64, i64),
}

impl Line {
    /// Those of `count` samples, by number, that lie among the pixels of
    /// `texels`: any other one is clear.
    fn within(&self, texels: &Texels, count: usize) -> Range<usize> {
        let columns = steps_within(self.at.0, self.step.0, last_of(texels.width), count);
        let rows = steps_within(self.at.1, self.step.1, last_of(texels.height), count);
        let start = columns.start.max(rows.start);
        start..columns.end.min(rows.end).max(start)
    }
}

/// Where the last of `length` pixels lies, which has none after it to blend
/// with: samples lie before it.
fn last_of(length: usize) -> i64 {
    i64::try_from(length - 1).unwrap_or(0) * ONE
}

/// The numbers under `count` of the steps by `step` from `at` that are from
/// 0 up to `limit`.
fn steps_within(at: i64, step: i64, limit: i64, count: usize) -> Range<usize> {
    let (at, step) = if step < 0 { (limit - 1 - at, -step) } else { (at, step) };
    if step == 0 {
        return if (0..limit).contains(&at) { 0..count } else { 0..0 };
    }
    // The first step that reaches a place `distance` away.
    let first = |distance: i64| {
        let steps = if distance > 0 { (distance - 1) / step + 1 } else { 0 };
        usize::try_from(steps).unwrap_or(count).min(count)
    };
    let start = first(at.saturating_neg());
    start..first(limit.saturating_sub(at)).max(start)
}

/// `value` in fixed point, held far inside what sums of it may reach.
fn fixed(value: f64) -> i64 {
    const LIMIT: f64 = (1_i64 << 46) as f64;
    // In range after the clamp, so the cast drops only the fraction.
    #[expect(clippy::cast_possible_truncation, reason = "held far inside i64's range")]
    let fixed = (value * ONE as f64).round().clamp(-LIMIT, LIMIT) as i64;
    fixed
}

/// The number of the pixel at `place`, which is not negative, and how far
/// beyond it `place` is, in parts of 256.
#[inline(always)]
#[expect(clippy::cast_possible_truncation, reason = "the shift and the mask leave what fits")]
#[expect(clippy::cast_sign_loss, reason = "a place among the pixels is not negative")]
fn split(place: i64) -> (usize, u32) {
    ((place >> 32) as usize, (place >> 24) as u32 & 0xff)
}

/// How many samples are taken together: as many as a vector holds.
const TOGETHER: usize = 8;

/// The four of a sprite's pixels around each of a few samples, two of a row
/// together, and how far from the first of them to the others each sample
/// lies, in parts of 256.
struct Around {
    above: [u64; TOGETHER],
    below: [u64; TOGETHER],
    right: [u32; TOGETHER],
    down: [u32; TOGETHER],
}

impl Around {
    /// The samples, each blended from the four pixels around it.
    #[inline(always)]
    fn samples(&self) -> Bytes {
        let mut samples = [0; TOGETHER];
        for (at, sample) in samples.iter_mut().enumerate() {
            let sampled = |pair| within_pair(pair, self.right[at]);
            let (upper, lower) = (sampled(self.above[at]), sampled(self.below[at]));
            *sample = between(upper, lower, self.down[at]);
        }
        let mut channels = [0; CHANNELS];
        for (channels, sample) in channels.as_chunks_mut().0.iter_mut().zip(samples) {
            *channels = u32::to_le_bytes(sample);
        }
        channels
    }
}

/// Lays the samples of `walk` over `rows` of `across` pixels, the first of
/// which is as far from the corner as `from` says: right and down.
#[inline(always)]
fn lay_rows<'r, const TINTED: bool, const LIGHT: bool>(
    rows: impl Iterator<Item = &'r mut [[u8; 4]]>,
    texels: &Texels,
    (walk, from, across): (Walk, (i32, i32), usize),
    factors: [u16; 4],
) {
    let factors = std::array::from_fn(|channel| factors[channel % 4]);
    let rows = rows.zip(from.1..);
    if walk.across.1 == 0 && walk.down.0 == 0 {
        lay_upright::<TINTED, LIGHT>(rows, texels, (walk, from.0, across), &factors);
        return;
    }
    for (to, down) in rows {
        lay_turned::<TINTED, LIGHT>(to, texels, walk.line(from.0, down), &factors);
    }
}

/// Lays a row of samples that go across the sprite's rows.
#[inline(always)]
fn lay_turned<const TINTED: bool, const LIGHT: bool>(
    to: &mut [[u8; 4]],
    texels: &Texels,
    line: Line,
    factors: &Factors,
) {
    let within = line.within(texels, to.len());
    // At most the length of a row, so the cast is exact.
    let first = within.start as i64;
    let (mut u, mut v) = (line.at.0 + line.step.0 * first, line.at.1 + line.step.1 * first);
    for to in to[within].chunks_mut(TOGETHER) {
        let nothing = [0; TOGETHER];
        let (above, below) = ([0; TOGETHER], [0; TOGETHER]);
        let mut around = Around { above, below, right: nothing, down: nothing };
        for at in 0..to.len() {
            let ((column, right), (row, down)) = (split(u), split(v));
            (u, v) = (u + line.step.0, v + line.step.1);
            let index = row * texels.width + column;
            around.above[at] = texels.pair(index);
            around.below[at] = texels.pair(index + texels.width);
            (around.right[at], around.down[at]) = (right, down);
        }
        put::<TINTED, LIGHT>(to, around.samples(), factors);
    }
}

/// The most pixels of a row whose samples are kept from one row to the next:
/// those of a tile.
const STRIP: usize = 256;

/// Lays a sprite that isn't turned over `rows` of `across` pixels, each with
/// how far down it is, from the pixel `right` from the corner on.
///
/// All rows sample the same places of the sprite's rows, and rows beside one
/// another mostly the same two rows of it, so a row of the sprite is sampled
/// once and kept for as long as it is needed.
#[inline(always)]
fn lay_upright<'r, const TINTED: bool, const LIGHT: bool>(
    rows: impl Iterator<Item = (&'r mut [[u8; 4]], i32)>,
    texels: &Texels,
    (walk, right, across): (Walk, i32, usize),
    factors: &Factors,
) {
    let strips = (0..across).step_by(STRIP).zip((right..).step_by(STRIP));
    let mut strips: Vec<Strip> = strips
        .map(|(start, right)| {
            Strip::new(start, (walk.line(right, 0), STRIP.min(across - start)), texels)
        })
        .collect();
    for (to, down) in rows {
        // Past the last of the sprite's rows is none to blend with.
        let (_, v) = walk.line(right, down).at;
        if v < 0 || v >= last_of(texels.height) {
            continue;
        }
        let (row, below) = split(v);
        for strip in &mut strips {
            strip.lay::<TINTED, LIGHT>(to, texels, (row, below), factors);
        }
    }
}

/// The columns of a few pixels that a sprite which isn't turned lies on.
struct Strip {
    /// Those of the pixels it touches.
    columns: Range<usize>,
    from: Across,
    /// The two rows of the sprite sampled last, by their numbers.
    kept: [(usize, Vec<[u8; 4]>); 2],
    /// What lies between those two. Rows go through memory from one step to
    /// the next: taken together in one, the steps don't become vectors.
    mixed: Vec<[u8; 4]>,
}

/// Where in a row of the sprite's pixels a row of samples is taken.
enum Across {
    /// Each beside the last one, as it is where the sprite isn't sized: the
    /// first's pixel, and how far all of them lie beyond theirs.
    Beside(usize, u32),
    /// The pixel of each, how far it lies beyond that, and room for the
    /// pixel with the one after it.
    Apart(Vec<usize>, Vec<u32>, Vec<u64>),
}

/// The number of no row.
const NO_ROW: usize = usize::MAX;

impl Strip {
    /// That of `count` samples of `line`, the first at the column `start`.
    #[inline(always)]
    fn new(start: usize, (line, count): (Line, usize), texels: &Texels) -> Strip {
        let within = steps_within(line.at.0, line.step.0, last_of(texels.width), count);
        let place = |number: usize| split(line.at.0 + line.step.0 * number as i64);
        let from = if line.step.0 == ONE && !within.is_empty() {
            let (first, part) = place(within.start);
            Across::Beside(first, part)
        } else {
            let (places, parts) = within.clone().map(place).unzip();
            Across::Apart(places, parts, vec![0; within.len()])
        };
        let row = || vec![[0; 4]; within.len()];
        let columns = start + within.start..start + within.end;
        Strip { columns, from, kept: [(NO_ROW, row()), (NO_ROW, row())], mixed: row() }
    }

    /// Lays its part of the row `to`, whose samples are `below` 256ths from
    /// the sprite's row `row` to the next.
    #[inline(always)]
    fn lay<const TINTED: bool, const LIGHT: bool>(
        &mut self,
        to: &mut [[u8; 4]],
        texels: &Texels,
        (row, below): (usize, u32),
        factors: &Factors,
    ) {
        let to = &mut to[self.columns.clone()];
        if to.is_empty() {
            return;
        }
        if let (&Across::Beside(first, 0), 0) = (&self.from, below) {
            // Each sample is a pixel of the sprite's.
            let from = &texels.row(row)[first..first + to.len()];
            // The ring around an opaque sprite's pixels is clear.
            let in_ring = row == 0 || first == 0 || first + to.len() == texels.width;
            if texels.opaque && !TINTED && !LIGHT && !in_ring {
                to.copy_from_slice(from);
                return;
            }
            put_row::<TINTED, LIGHT>(to, from, factors);
            return;
        }
        if self.kept[1].0 == row {
            self.kept.swap(0, 1);
        }
        self.keep(0, texels.row(row), row);
        if below > 0 {
            self.keep(1, texels.row(row + 1), row + 1);
        }
        let [(_, upper), (_, lower)] = &self.kept;
        let samples = if below > 0 {
            blend(&mut self.mixed, (upper, lower), below);
            &self.mixed
        } else {
            upper
        };
        put_row::<TINTED, LIGHT>(to, samples, factors);
    }

    /// Samples `from`, the sprite's row `row`, into the place `place`, if it
    /// isn't there.
    #[inline(always)]
    fn keep(&mut self, place: usize, from: &[[u8; 4]], row: usize) {
        let (kept_row, kept) = &mut self.kept[place];
        if std::mem::replace(kept_row, row) == row {
            return;
        }
        match &mut self.from {
            &mut Across::Beside(first, part) => {
                blend(kept, (&from[first..], &from[first + 1..]), part);
            }
            Across::Apart(places, parts, pairs) => {
                for (pair, &place) in pairs.iter_mut().zip(&*places) {
                    *pair = pair_of(from.get(place..).unwrap_or_default());
                }
                for ((kept, &pair), &part) in kept.iter_mut().zip(&*pairs).zip(&*parts) {
                    *kept = within_pair(pair, part).to_le_bytes();
                }
            }
        }
    }
}

/// Makes each pixel of `to` lie `part` 256ths of the way from its own in one
/// row to its own in the other.
#[inline(always)]
fn blend(to: &mut [[u8; 4]], (one, other): (&[[u8; 4]], &[[u8; 4]]), part: u32) {
    let pixels = one.iter().zip(other);
    for (to, (one, other)) in to.iter_mut().zip(pixels) {
        let [one, other] = [*one, *other].map(u32::from_le_bytes);
        *to = between(one, other, part).to_le_bytes();
    }
}

/// The first two pixels of `row`, the second above the bits of the first;
/// clear where there is none.
#[inline(always)]
fn pair_of(row: &[[u8; 4]]) -> u64 {
    row.as_flattened().first_chunk().map_or(0, |pair| u64::from_le_bytes(*pair))
}

/// What lies `part` 256ths of the way from the first of `pair` to the second.
#[inline(always)]
#[expect(clippy::cast_possible_truncation, reason = "takes the pair's first pixel")]
fn within_pair(pair: u64, part: u32) -> u32 {
    between(pair as u32, (pair >> 32) as u32, part)
}

/// The channels of a few pixels, one after another.
const CHANNELS: usize = TOGETHER * 4;
type Bytes = [u8; CHANNELS];
/// What multiplies each of them, in 256ths.
type Factors = [u16; CHANNELS];

#[inline(always)]
fn bytes(pixels: &[[u8; 4]; TOGETHER]) -> Bytes {
    let mut bytes = [0; CHANNELS];
    bytes.copy_from_slice(pixels.as_flattened());
    bytes
}

/// The first few of `row`, and clear ones after its end.
#[inline(always)]
fn pixels(row: &[[u8; 4]]) -> Bytes {
    if let Some(row) = row.first_chunk::<TOGETHER>() {
        return bytes(row);
    }
    let mut pixels = [[0; 4]; TOGETHER];
    pixels.iter_mut().zip(row).for_each(|(pixel, from)| *pixel = *from);
    bytes(&pixels)
}

/// Puts `samples` over the pixels of `to`, of which there are as many.
#[inline(always)]
fn put_row<const TINTED: bool, const LIGHT: bool>(
    to: &mut [[u8; 4]],
    samples: &[[u8; 4]],
    factors: &Factors,
) {
    for (to, samples) in to.chunks_mut(TOGETHER).zip(samples.chunks(TOGETHER)) {
        put::<TINTED, LIGHT>(to, pixels(samples), factors);
    }
}

/// Puts `samples` over the pixels of `to`, which are as many or fewer.
#[inline(always)]
fn put<const TINTED: bool, const LIGHT: bool>(
    to: &mut [[u8; 4]],
    mut samples: Bytes,
    factors: &Factors,
) {
    if samples == [0; CHANNELS] {
        return;
    }
    if TINTED {
        for (sample, factor) in samples.iter_mut().zip(factors) {
            *sample = ((u16::from(*sample) * factor) >> 8) as u8;
        }
    }
    let mut laid = pixels(to);
    if LIGHT {
        // Light falls on what is beneath as `BlendMode::Screen` blends: each
        // channel by what the light's own leaves of it, and the light's added.
        for (under, light) in laid.iter_mut().zip(samples) {
            let left = u16::from(255 - light);
            *under = (((u16::from(*under) * left + 255) >> 8) as u8).wrapping_add(light);
        }
    } else {
        for (under, over) in laid.as_chunks_mut().0.iter_mut().zip(samples.as_chunks().0) {
            *under = one_over(u32::from_le_bytes(*under), u32::from_le_bytes(*over)).to_le_bytes();
        }
    }
    if let Some(to) = to.as_flattened_mut().first_chunk_mut::<CHANNELS>() {
        *to = laid;
    } else {
        to.iter_mut().zip(laid.as_chunks().0).for_each(|(to, laid)| *to = *laid);
    }
}

impl Texels {
    /// The pixel numbered `index`, counted along the rows, and above its
    /// bits those of the one after.
    #[inline(always)]
    fn pair(&self, index: usize) -> u64 {
        pair_of(self.from(index))
    }
}

/// The pixel `part` 256ths of the way from `one` to `other`.
#[inline(always)]
fn between(one: u32, other: u32, part: u32) -> u32 {
    let rest = 256 - part;
    let even = ((one & EVEN) * rest + (other & EVEN) * part) >> 8 & EVEN;
    let odd = ((one >> 8 & EVEN) * rest + (other >> 8 & EVEN) * part) & !EVEN;
    even | odd
}

#[cfg(test)]
mod tests;
