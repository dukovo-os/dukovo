// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Color filters: what the screens show with its colors changed for a
//! person who sees them otherwise (ADR 0887).
//!
//! A filter is one matrix of three rows and an offset, in whole
//! numbers with [`FRACTION`] bits after the point. It is applied to
//! each pixel that was just drawn, as the pixel is stored: no pixel is
//! made linear first, so a filter costs nine multiplications a pixel
//! and no table.
//!
//! *Inverted* turns each channel around, and *grayscale* gives all
//! three the pixel's lightness (the weights of Rec. 709).
//!
//! The three corrections are for a person who tells some colors apart
//! poorly. Such a person misses, or has little of, one signal: how
//! much greener than red a color is, for the two red-green kinds, and
//! how much greener than blue, for the blue-yellow kind. A correction
//! adds that signal to channels the person does see well:
//!
//! - *red-green*, for weak green (deuteranomaly): what is greener than
//!   it is red becomes lighter and bluer, and what is redder keeps its
//!   red and loses green and blue.
//! - *red-green-weak-red* (protanomaly): a red is dark to this person
//!   already, so it is not made darker: what is redder than it is green
//!   becomes bluer, towards pink, and what is greener a little lighter
//!   and less blue.
//! - *blue-yellow* (tritanomaly): what is greener than it is blue
//!   becomes yellower, and what is bluer a deeper blue.
//!
//! Each adds a multiple of a difference of two channels, so a gray,
//! whose channels are equal, stays the gray it was. The matrices are
//! our own. A test works out, from the published cone model
//! (Hunt-Pointer-Estevez's cone responses; the two anchor colors of
//! Viénot, Brettel and Mollon, 1999), which pairs of colors a person
//! with no such signal at all cannot tell apart, and holds that the
//! correction leaves no such pair closer and tells most of them apart
//! about as well as the pair differed to begin with.

use core::cell::Cell;

use crate::tint::Tint;

/// The bits after the point of a filter's numbers.
const FRACTION: u32 = 12;

/// One, in a filter's numbers.
const ONE: i32 = 1 << FRACTION;

/// The most a channel holds.
const FULL: i32 = 255;

/// How much of the missing signal a correction adds at full strength,
/// in hundredths.
const ADDED: i32 = 70;

/// A pixel's lightness from its red, green and blue, in a filter's
/// numbers: the weights of Rec. 709, which add up to one.
const LIGHTNESS: [i32; 3] = [871, 2929, 296];

/// The filters a person may choose (`colors.filter`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// The colors as they are.
    #[default]
    None,
    /// Each color turned around: black is white.
    Inverted,
    /// No colors, only how light each is.
    Grayscale,
    /// Grayscale, turned around.
    InvertedGrayscale,
    /// For weak green.
    RedGreen,
    /// For weak red.
    RedGreenWeakRed,
    /// For weak blue.
    BlueYellow,
}

/// Every kind with its word in the settings.
const WORDS: [(Kind, &str); 7] = [
    (Kind::None, "none"),
    (Kind::Inverted, "inverted"),
    (Kind::Grayscale, "grayscale"),
    (Kind::InvertedGrayscale, "inverted-grayscale"),
    (Kind::RedGreen, "red-green"),
    (Kind::RedGreenWeakRed, "red-green-weak-red"),
    (Kind::BlueYellow, "blue-yellow"),
];

impl Kind {
    /// Every kind, in the order the settings' page has them.
    pub const ALL: [Kind; 7] = [
        Kind::None,
        Kind::Inverted,
        Kind::Grayscale,
        Kind::InvertedGrayscale,
        Kind::RedGreen,
        Kind::RedGreenWeakRed,
        Kind::BlueYellow,
    ];

    /// The kind `word` names in the settings, if it names one.
    pub fn parse(word: &str) -> Option<Kind> {
        WORDS.iter().find(|(_, its)| *its == word).map(|(kind, _)| *kind)
    }

    /// The kind's word in the settings.
    pub fn word(self) -> &'static str {
        WORDS.iter().find(|(kind, _)| *kind == self).map_or("none", |(_, word)| word)
    }

    /// What is said when the filter is turned on.
    pub fn said(self) -> &'static str {
        match self {
            Kind::None => "Colors as they are",
            Kind::Inverted => "Colors inverted",
            Kind::Grayscale => "Colors in grayscale",
            Kind::InvertedGrayscale => "Colors in inverted grayscale",
            Kind::RedGreen => "Colors for weak green",
            Kind::RedGreenWeakRed => "Colors for weak red",
            Kind::BlueYellow => "Colors for weak blue",
        }
    }

    /// Whether `colors.strength` changes what the kind does.
    fn has_strength(self) -> bool {
        !matches!(self, Kind::None | Kind::Inverted)
    }
}

/// A filter: for each of red, green and blue, how much of the three
/// goes into it, what is added, and the most it may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    rows: [[i32; 3]; 3],
    offset: [i32; 3],
    /// The most each channel may be, [`FULL`] but for a filter with a
    /// tint after it, where it is the tint's gain of `FULL`.
    most: [i32; 3],
}

/// The filter that changes nothing.
const SAME: Filter = Filter::scaling([ONE; 3]);

impl Filter {
    /// The filter of `kind` at `strength`, 0 to 100, or none if it
    /// would change nothing.
    pub fn of(kind: Kind, strength: u8) -> Option<Filter> {
        let strength = if kind.has_strength() { i32::from(strength.min(100)) } else { 100 };
        let filter = match kind {
            Kind::None => SAME,
            Kind::Inverted => SAME.inverted(),
            Kind::Grayscale => grayscale(strength),
            Kind::InvertedGrayscale => grayscale(strength).inverted(),
            // Greener than red: lighter and bluer.
            Kind::RedGreen => correction([0, 100, 100], (1, 0), strength),
            // Redder than green: bluer, and hardly darker.
            Kind::RedGreenWeakRed => correction([0, 30, -100], (1, 0), strength),
            // Greener than blue: yellower.
            Kind::BlueYellow => correction([100, 100, 0], (1, 2), strength),
        };
        (filter != SAME).then_some(filter)
    }

    /// The filter that scales red, green and blue by `gains`, in a
    /// filter's numbers, and adds nothing.
    pub(crate) const fn scaling(gains: [i32; 3]) -> Filter {
        Filter {
            rows: [[gains[0], 0, 0], [0, gains[1], 0], [0, 0, gains[2]]],
            offset: [0; 3],
            most: [FULL; 3],
        }
    }

    /// One filter that does what this filter does and then makes the
    /// light warmer by `tint`.
    ///
    /// Each row is scaled by the tint's gain in whole numbers, rounded
    /// as [`Filter::color`] rounds, so the result is the same on every
    /// machine. The most a channel may be is scaled too, which holds a
    /// color this filter carries beyond a channel where two passes would
    /// hold it: one filter makes what the two make in turn to within one
    /// in a channel, for every color.
    pub fn tinted(self, tint: Tint) -> Filter {
        let gains = tint.gains().map(i64::from);
        let scaled = |gain: i64, part: i32| {
            ((gain * i64::from(part) + i64::from(ONE) / 2) >> FRACTION) as i32
        };
        let mut filter = self;
        for (row, gain) in gains.into_iter().enumerate() {
            filter.rows[row] = self.rows[row].map(|part| scaled(gain, part));
            filter.offset[row] = scaled(gain, self.offset[row]);
            filter.most[row] = scaled(gain, self.most[row]);
        }
        filter
    }

    /// This filter, and then each channel turned around. Only for a
    /// filter with no tint, whose channels may be all they can be.
    fn inverted(self) -> Filter {
        Filter {
            rows: self.rows.map(|row| row.map(|part| -part)),
            offset: self.offset.map(|added| FULL * ONE - added),
            most: self.most,
        }
    }

    /// One channel of the color `[red, green, blue]` filtered, before
    /// it is held to what a channel may be: `added` is the row's
    /// offset for this pixel.
    fn channel(&self, row: usize, color: [i32; 3], added: i32) -> i32 {
        let [red, green, blue] = self.rows[row];
        let sum = red * color[0] + green * color[1] + blue * color[2] + added;
        // To the nearest whole number; a shift rounds down for a
        // negative sum too.
        (sum + ONE / 2) >> FRACTION
    }

    /// The color `[red, green, blue]`, filtered.
    pub fn color(&self, color: [u8; 3]) -> [u8; 3] {
        let from = color.map(i32::from);
        let made =
            |row: usize| self.channel(row, from, self.offset[row]).clamp(0, self.most[row]) as u8;
        [made(0), made(1), made(2)]
    }

    /// Filters a row of pixels of four bytes each: blue, green, red
    /// and a byte that is kept, as XRGB8888 has them in memory. Bytes
    /// after the last whole pixel are left.
    pub fn row(&self, pixels: &mut [u8]) {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let [red, green, blue] = self.color([pixel[2], pixel[1], pixel[0]]);
            (pixel[0], pixel[1], pixel[2]) = (blue, green, red);
        }
    }

    /// Filters a row of pixels whose colors are multiplied by their
    /// fourth byte, how much of the pixel shows: ARGB8888 as the
    /// pointer's picture has it. What is added is added by as much as
    /// shows, so a pixel that shows nothing stays nothing.
    pub fn row_with_alpha(&self, pixels: &mut [u8]) {
        self.premultiplied(pixels, [2, 1, 0]);
    }

    /// Filters a picture of pixels of four bytes each: red, green,
    /// blue and how much of the pixel shows, with the colors multiplied
    /// by it, as `dukui_render` draws a picture. As
    /// [`Filter::row_with_alpha`] otherwise.
    pub fn rgba(&self, pixels: &mut [u8]) {
        self.premultiplied(pixels, [0, 1, 2]);
    }

    /// Filters pixels whose fourth byte is how much shows, and whose
    /// red, green and blue are at the byte places `places`.
    fn premultiplied(&self, pixels: &mut [u8], places: [usize; 3]) {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let shows = i32::from(pixel[3]);
            let from = places.map(|place| i32::from(pixel[place]));
            let made = |row: usize| {
                let added = self.offset[row] / FULL * shows;
                // As much of the most as shows, which is all of what
                // shows for a filter with no tint.
                let most = (self.most[row] * shows + FULL / 2) / FULL;
                self.channel(row, from, added).clamp(0, most) as u8
            };
            for (row, place) in places.into_iter().enumerate() {
                pixel[place] = made(row);
            }
        }
    }
}

/// A part of a picture, in pixels: its left, its top, its width and
/// its height.
pub type Part = (usize, usize, usize, usize);

impl Filter {
    /// Filters the pixels of `parts` of the picture in `bytes`, whose
    /// rows start `row_bytes` apart and hold four bytes a pixel. With
    /// `alpha` the pixels' colors are multiplied by how much of each
    /// shows ([`Filter::row_with_alpha`]). What of a part lies outside
    /// the picture is left out.
    ///
    /// The picture is lent as cells, as the memory of a picture a
    /// renderer draws in is: each row is filtered in memory of the
    /// filter's own and put back.
    ///
    /// No two of `parts` may share a pixel: it would be filtered twice.
    pub fn apply(&self, bytes: &[Cell<u8>], row_bytes: usize, parts: &[Part], alpha: bool) {
        if row_bytes == 0 {
            return;
        }
        let (width, height) = (row_bytes / 4, bytes.len() / row_bytes);
        let mut pixels = Vec::new();
        for &(left, top, wide, high) in parts {
            let (left, top) = (left.min(width), top.min(height));
            let (wide, high) = (wide.min(width - left), high.min(height - top));
            for row in top..top + high {
                let start = row * row_bytes + left * 4;
                let lent = &bytes[start..start + wide * 4];
                pixels.clear();
                pixels.extend(lent.iter().map(Cell::get));
                if alpha {
                    self.row_with_alpha(&mut pixels);
                } else {
                    self.row(&mut pixels);
                }
                for (cell, byte) in lent.iter().zip(&pixels) {
                    cell.set(*byte);
                }
            }
        }
    }
}

/// Grayscale at `strength` of 100: between the colors as they are and
/// each pixel's lightness in all three channels.
fn grayscale(strength: i32) -> Filter {
    let mut rows = [[0; 3]; 3];
    for (row, parts) in rows.iter_mut().enumerate() {
        for (part, weight) in parts.iter_mut().zip(LIGHTNESS) {
            *part = weight * strength / 100;
        }
        // What the weights lost to rounding stays with the channel
        // itself, so that the row adds up to one and a gray stays.
        parts[row] += ONE - parts.iter().sum::<i32>();
    }
    Filter { rows, ..SAME }
}

/// A correction at `strength` of 100: to red, green and blue is added
/// `into` hundredths, times [`ADDED`], of how much more the pixel has
/// of the channel `more` than of the channel `less` (`signal`).
fn correction(into: [i32; 3], signal: (usize, usize), strength: i32) -> Filter {
    let (more, less) = signal;
    let mut filter = SAME;
    for (row, share) in filter.rows.iter_mut().zip(into) {
        // In this order nothing is larger than a channel's number holds.
        let added = ONE * ADDED / 100 * share / 100 * strength / 100;
        row[more] += added;
        row[less] -= added;
    }
    filter
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 7] = Kind::ALL;

    fn filter(kind: Kind) -> Filter {
        Filter::of(kind, 100).unwrap()
    }

    #[test]
    fn a_kind_is_named_by_one_word() {
        for kind in KINDS {
            assert_eq!(Kind::parse(kind.word()), Some(kind));
        }
        assert_eq!(Kind::parse("greyscale"), None);
        assert_eq!(Kind::parse(""), None);
    }

    #[test]
    fn what_changes_nothing_is_no_filter() {
        assert_eq!(Filter::of(Kind::None, 100), None);
        for kind in [Kind::Grayscale, Kind::RedGreen, Kind::RedGreenWeakRed, Kind::BlueYellow] {
            assert_eq!(Filter::of(kind, 0), None);
            assert!(Filter::of(kind, 1).is_some() || kind != Kind::Grayscale);
        }
        // Inverted has no strength.
        assert_eq!(Filter::of(Kind::Inverted, 0), Filter::of(Kind::Inverted, 100));
        assert_eq!(Filter::of(Kind::InvertedGrayscale, 0), Filter::of(Kind::Inverted, 100));
        // More than all is all.
        assert_eq!(Filter::of(Kind::RedGreen, 250), Filter::of(Kind::RedGreen, 100));
    }

    #[test]
    fn inverted_turns_each_channel_around_and_twice_is_as_it_was() {
        let inverted = filter(Kind::Inverted);
        assert_eq!(inverted.color([0, 0, 0]), [255, 255, 255]);
        assert_eq!(inverted.color([255, 128, 1]), [0, 127, 254]);
        for value in 0..=255 {
            let color = [value, 255 - value, value / 2];
            assert_eq!(inverted.color(inverted.color(color)), color);
        }
    }

    #[test]
    fn grayscale_is_the_lightness_in_every_channel() {
        let gray = filter(Kind::Grayscale);
        assert_eq!(gray.color([255, 0, 0]), [54, 54, 54]);
        assert_eq!(gray.color([0, 255, 0]), [182, 182, 182]);
        assert_eq!(gray.color([0, 0, 255]), [18, 18, 18]);
        assert_eq!(gray.color([255, 255, 255]), [255, 255, 255]);
        assert_eq!(filter(Kind::InvertedGrayscale).color([255, 0, 0]), [201, 201, 201]);
        // Half of it is halfway.
        let half = Filter::of(Kind::Grayscale, 50).unwrap();
        assert_eq!(half.color([255, 0, 0]), [155, 27, 27]);
    }

    #[test]
    fn a_gray_stays_the_gray_it_was_but_inverted() {
        for kind in [Kind::Grayscale, Kind::RedGreen, Kind::RedGreenWeakRed, Kind::BlueYellow] {
            for strength in [1, 33, 50, 99, 100] {
                let filter = Filter::of(kind, strength).unwrap();
                for row in filter.rows {
                    assert_eq!(row.iter().sum::<i32>(), ONE, "{kind:?} at {strength}");
                }
                for value in 0..=255 {
                    assert_eq!(filter.color([value; 3]), [value; 3], "{kind:?} at {strength}");
                }
            }
        }
    }

    #[test]
    fn the_corrections_are_the_ones_written_down() {
        let hundredths = |part: i32| (f64::from(part) * 100.0 / f64::from(ONE)).round() as i32;
        let parts = |kind| filter(kind).rows.map(|row| row.map(hundredths));
        assert_eq!(parts(Kind::RedGreen), [[100, 0, 0], [-70, 170, 0], [-70, 70, 100]]);
        assert_eq!(parts(Kind::RedGreenWeakRed), [[100, 0, 0], [-21, 121, 0], [70, -70, 100]]);
        assert_eq!(parts(Kind::BlueYellow), [[100, 70, -70], [0, 170, -70], [0, 0, 100]]);
        // What they do to the colors they are for.
        assert_eq!(filter(Kind::RedGreen).color([0, 255, 0]), [0, 255, 178]);
        assert_eq!(filter(Kind::RedGreen).color([255, 0, 0]), [255, 0, 0]);
        assert_eq!(filter(Kind::RedGreenWeakRed).color([255, 51, 51]), [255, 8, 194]);
        assert_eq!(filter(Kind::BlueYellow).color([0, 255, 0]), [178, 255, 0]);
        assert_eq!(filter(Kind::BlueYellow).color([255, 255, 0]), [255, 255, 0]);
    }

    #[test]
    fn a_row_is_filtered_pixel_by_pixel_and_its_fourth_byte_kept() {
        let mut row = [1, 2, 3, 9, 250, 0, 0, 7, 5, 5];
        filter(Kind::Inverted).row(&mut row);
        assert_eq!(row, [254, 253, 252, 9, 5, 255, 255, 7, 5, 5]);
    }

    #[test]
    fn a_pixel_that_shows_in_part_stays_within_what_shows() {
        // Nothing, half of white, all of black, half of a red.
        let mut row = [0, 0, 0, 0, 128, 128, 128, 128, 0, 0, 0, 255, 0, 0, 100, 128];
        filter(Kind::Inverted).row_with_alpha(&mut row);
        assert_eq!(row, [0, 0, 0, 0, 0, 0, 0, 128, 255, 255, 255, 255, 128, 128, 28, 128]);
        // A pixel that shows wholly is filtered as one with no alpha.
        for kind in KINDS.into_iter().skip(1) {
            let (mut with, mut without) = ([10, 200, 90, 255], [10, 200, 90, 255]);
            filter(kind).row_with_alpha(&mut with);
            filter(kind).row(&mut without);
            assert_eq!(with, without, "{kind:?}");
        }
    }

    #[test]
    fn a_picture_in_rgba_is_filtered_as_one_in_bgra() {
        let pixels = [[10, 200, 90, 255], [30, 60, 90, 128], [0, 0, 0, 0], [255, 0, 0, 255]];
        for kind in KINDS.into_iter().skip(1) {
            for pixel in pixels {
                let (mut rgba, mut bgra) = (pixel, [pixel[2], pixel[1], pixel[0], pixel[3]]);
                filter(kind).rgba(&mut rgba);
                filter(kind).row_with_alpha(&mut bgra);
                assert_eq!(rgba, [bgra[2], bgra[1], bgra[0], bgra[3]], "{kind:?} {pixel:?}");
            }
        }
        // Grayscale makes a red pixel that shows in part gray, within
        // what shows, and keeps how much shows.
        let mut row = [128, 0, 0, 128, 0, 0, 0, 0];
        filter(Kind::Grayscale).rgba(&mut row);
        assert_eq!(row, [27, 27, 27, 128, 0, 0, 0, 0]);
    }

    // The cone model, for the test of the corrections.

    type Matrix = [[f64; 3]; 3];

    /// Linear sRGB to CIE XYZ, and XYZ to the responses of the long,
    /// medium and short cones (Hunt-Pointer-Estevez).
    const TO_XYZ: Matrix = [
        [0.412_456_4, 0.357_576_1, 0.180_437_5],
        [0.212_672_9, 0.715_152_2, 0.072_175_0],
        [0.019_333_9, 0.119_192_0, 0.950_304_1],
    ];
    const TO_CONES: Matrix =
        [[0.389_71, 0.688_98, -0.078_68], [-0.229_81, 1.183_40, 0.046_41], [0.0, 0.0, 1.0]];

    fn times(a: &Matrix, b: &Matrix) -> Matrix {
        let mut made = [[0.0; 3]; 3];
        for (row, parts) in made.iter_mut().enumerate() {
            for (column, part) in parts.iter_mut().enumerate() {
                *part = (0..3).map(|k| a[row][k] * b[k][column]).sum();
            }
        }
        made
    }

    fn of(matrix: &Matrix, color: [f64; 3]) -> [f64; 3] {
        matrix.map(|row| row[0] * color[0] + row[1] * color[1] + row[2] * color[2])
    }

    fn inverse(m: &Matrix) -> Matrix {
        let minor = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let determinant: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
        let mut made = [[0.0; 3]; 3];
        for (row, parts) in made.iter_mut().enumerate() {
            for (column, part) in parts.iter_mut().enumerate() {
                *part = minor(column, row) / determinant;
            }
        }
        made
    }

    /// What a person sees who has no cone of the kind `missing`, as a
    /// matrix over linear sRGB: the missing cone's response is made up
    /// from the other two, so that the two `anchors` look as they do
    /// to anyone (Viénot, Brettel and Mollon's construction).
    fn seen_without(missing: usize, anchors: [[f64; 3]; 2]) -> Matrix {
        let to_cones = times(&TO_CONES, &TO_XYZ);
        let [one, other] = [(missing + 1) % 3, (missing + 2) % 3];
        let [a, b] = anchors.map(|anchor| of(&to_cones, anchor));
        // Two equations in the two shares of the cones that are there.
        let determinant = a[one] * b[other] - a[other] * b[one];
        let share_one = (a[missing] * b[other] - a[other] * b[missing]) / determinant;
        let share_other = (a[one] * b[missing] - a[missing] * b[one]) / determinant;
        let mut made_up = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        made_up[missing] = [0.0; 3];
        made_up[missing][one] = share_one;
        made_up[missing][other] = share_other;
        times(&inverse(&to_cones), &times(&made_up, &to_cones))
    }

    fn linear(stored: f64) -> f64 {
        if stored <= 0.040_45 { stored / 12.92 } else { ((stored + 0.055) / 1.055).powf(2.4) }
    }

    fn stored(linear: f64) -> f64 {
        let linear = linear.clamp(0.0, 1.0);
        if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 }
    }

    /// How far apart two stored colors look through `seen`, in stored
    /// channel values.
    fn apart(seen: &Matrix, one: [u8; 3], other: [u8; 3]) -> f64 {
        let looks = |color: [u8; 3]| {
            of(seen, color.map(|c| linear(f64::from(c) / 255.0))).map(|c| stored(c) * 255.0)
        };
        let (a, b) = (looks(one), looks(other));
        (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f64>().sqrt()
    }

    /// The pairs of colors a person seeing by `seen` cannot tell
    /// apart, which do differ to others by 20 or more: each a color
    /// and the color the lost direction leads to from it.
    fn confused(seen: &Matrix) -> Vec<([u8; 3], [u8; 3])> {
        // The direction no color moves along, as `seen` shows it: any
        // column of what `seen` takes away.
        let lost: [f64; 3] = core::array::from_fn(|row| f64::from(row == 1) - seen[row][1]);
        let mut pairs = Vec::new();
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f64 / f64::from(1_u32 << 24)
        };
        while pairs.len() < 3000 {
            let one = [next(), next(), next()].map(|c| (c * 255.0).round() as u8);
            let far = (next() - 0.5) * 1.2;
            let from = one.map(|c| linear(f64::from(c) / 255.0));
            let to: [f64; 3] = core::array::from_fn(|c| from[c] + far * lost[c]);
            if to.iter().any(|c| !(0.0..=1.0).contains(c)) {
                continue;
            }
            let other = to.map(|c| (stored(c) * 255.0).round() as u8);
            let differ = (0..3).map(|c| (f64::from(one[c]) - f64::from(other[c])).powi(2));
            if differ.sum::<f64>().sqrt() >= 20.0 {
                pairs.push((one, other));
            }
        }
        pairs
    }

    #[test]
    fn each_correction_tells_apart_the_colors_its_kind_of_sight_confuses() {
        const WHITE: [f64; 3] = [1.0, 1.0, 1.0];
        const RED: [f64; 3] = [1.0, 0.0, 0.0];
        const BLUE: [f64; 3] = [0.0, 0.0, 1.0];
        let kinds = [
            (Kind::RedGreenWeakRed, seen_without(0, [WHITE, BLUE])),
            (Kind::RedGreen, seen_without(1, [WHITE, BLUE])),
            (Kind::BlueYellow, seen_without(2, [WHITE, RED])),
        ];
        for (kind, seen) in kinds {
            let correction = filter(kind);
            let pairs = confused(&seen);
            let mut gains = Vec::new();
            for (one, other) in &pairs {
                let before = apart(&seen, *one, *other);
                // They are confused: what is left is the rounding.
                assert!(before < 4.0, "{kind:?}: {one:?} and {other:?} are {before} apart");
                let after = apart(&seen, correction.color(*one), correction.color(*other));
                // No pair is closer, but for the rounding.
                assert!(after > before - 2.0, "{kind:?}: {one:?} and {other:?} came closer");
                let differed = (0..3)
                    .map(|c| (f64::from(one[c]) - f64::from(other[c])).powi(2))
                    .sum::<f64>()
                    .sqrt();
                gains.push((after - before) / differed);
            }
            gains.sort_by(f64::total_cmp);
            // Nineteen in twenty are told apart at all, and the pair
            // in the middle about as well as it differed to others.
            assert!(gains[pairs.len() / 20] > 0.05, "{kind:?}: {}", gains[pairs.len() / 20]);
            assert!(gains[pairs.len() / 2] > 0.6, "{kind:?}: {}", gains[pairs.len() / 2]);
        }
    }

    #[test]
    fn a_correction_for_another_kind_of_sight_helps_that_kind_less() {
        // The blue-yellow correction does little for a person without
        // the green signal, and the red-green one little for a person
        // without the blue: each is made for its own.
        const WHITE: [f64; 3] = [1.0, 1.0, 1.0];
        let no_green = seen_without(1, [WHITE, [0.0, 0.0, 1.0]]);
        let pairs = confused(&no_green);
        let gain = |kind| {
            let correction = filter(kind);
            let mut gains: Vec<f64> = pairs
                .iter()
                .map(|(one, other)| {
                    apart(&no_green, correction.color(*one), correction.color(*other))
                        - apart(&no_green, *one, *other)
                })
                .collect();
            gains.sort_by(f64::total_cmp);
            gains[gains.len() / 2]
        };
        assert!(gain(Kind::RedGreen) > 2.0 * gain(Kind::BlueYellow));
    }

    /// `bytes` as a picture's memory is lent.
    fn cells(bytes: &mut [u8]) -> &[Cell<u8>] {
        Cell::from_mut(bytes).as_slice_of_cells()
    }

    #[test]
    fn a_part_of_a_picture_is_filtered_and_the_rest_is_left() {
        let inverted = Filter::of(Kind::Inverted, 100).unwrap();
        // Four pixels wide and three high, with two bytes after each
        // row that are no pixel's.
        let row_bytes = 4 * 4 + 2;
        let mut bytes = vec![10u8; row_bytes * 3];
        inverted.apply(cells(&mut bytes), row_bytes, &[(1, 1, 2, 1), (3, 2, 9, 9)], false);
        let pixel = |bytes: &[u8], x: usize, y: usize| bytes[y * row_bytes + x * 4];
        for (x, y) in [(1, 1), (2, 1), (3, 2)] {
            assert_eq!(pixel(&bytes, x, y), 245, "the pixel at {x}, {y}");
        }
        for (x, y) in [(0, 0), (0, 1), (3, 1), (2, 2), (1, 0)] {
            assert_eq!(pixel(&bytes, x, y), 10, "the pixel at {x}, {y}");
        }
        // The fourth byte of a pixel and the bytes between the rows are
        // kept.
        assert_eq!(bytes[row_bytes + 4 + 3], 10);
        assert_eq!(bytes[row_bytes * 2 - 1], 10);
        // A part that begins outside the picture is nothing.
        let before = bytes.clone();
        inverted.apply(cells(&mut bytes), row_bytes, &[(4, 0, 1, 1), (0, 3, 1, 1)], false);
        assert_eq!(bytes, before);
        // A picture with alpha: a pixel that shows nothing stays so.
        let mut clear = vec![0u8; 4];
        inverted.apply(cells(&mut clear), 4, &[(0, 0, 1, 1)], true);
        assert_eq!(clear, [0, 0, 0, 0]);
    }

    #[test]
    fn a_filter_and_a_tint_in_one_do_what_they_do_in_turn() {
        // Each channel at every fifth value, which reaches 255, and next
        // to the ends and the middle: no color is left out, whatever a
        // filter carries it beyond.
        let mut steps: Vec<u8> = (0..=255).step_by(5).collect();
        steps.extend([1, 2, 127, 128, 253, 254]);
        let tints = [1, 37, 60, 100].map(|warmth| crate::tint::tint(warmth).unwrap());
        for kind in Kind::ALL {
            for strength in [1, 50, 100] {
                let first = Filter::of(kind, strength).unwrap_or(SAME);
                for tint in tints {
                    let (after, both) = (tint.filter(), first.tinted(tint));
                    for &red in &steps {
                        for &green in &steps {
                            for &blue in &steps {
                                let color = [red, green, blue];
                                let turn = after.color(first.color(color));
                                let one = both.color(color);
                                let near =
                                    one.iter().zip(turn).all(|(one, turn)| one.abs_diff(turn) <= 1);
                                assert!(
                                    near,
                                    "{kind:?} {strength} {tint:?} {color:?}: {one:?}, not {turn:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_color_a_correction_carries_beyond_a_channel_is_tinted_as_all_of_it() {
        let red_green = filter(Kind::RedGreen);
        let tint = crate::tint::tint(60).unwrap();
        // The correction makes this green lighter than a channel holds.
        assert_eq!(red_green.color([0, 255, 0])[1], 255);
        let warm_green = tint.filter().color([255; 3])[1];
        assert_eq!(red_green.tinted(tint).color([0, 255, 0])[1], warm_green);
    }

    #[test]
    fn a_tinted_picture_whose_pixels_show_in_part_is_held_as_much() {
        let tint = crate::tint::tint(100).unwrap();
        let both = filter(Kind::RedGreen).tinted(tint);
        let warm_green = tint.filter().color([255; 3])[1];
        // A green pixel that shows half, its color multiplied by half.
        let mut pixel = [0, 128, 0, 128];
        both.rgba(&mut pixel);
        let half = (u32::from(warm_green) * 128 + 127) / 255;
        assert!(u32::from(pixel[1]).abs_diff(half) <= 1, "{pixel:?}, green near {half}");
    }

    #[test]
    fn offsets_carry_through_a_later_tint() {
        let inverted = filter(Kind::Inverted);
        let warm = crate::tint::tint(100).unwrap();
        let both = inverted.tinted(warm);
        assert_eq!(both.color([0, 0, 0]), warm.filter().color([255; 3]));
        assert_eq!(both.color([255, 255, 255]), [0, 0, 0]);
    }
}
