// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What lies beneath a frame of glass, blurred (ADR 0879).
//!
//! A frame of glass shows a blurred picture of what is under it, with
//! the frame's tint over it. The picture is kept coarse, one pixel for
//! a square of [`COARSE`] by [`COARSE`] of the screen's: what is
//! blurred as far as a frame's is has no detail a finer one would
//! keep, and a sixteenth of the pixels is a sixteenth of the work.
//! Everything here is whole numbers, so that a picture is the same
//! bits on every machine.

use crate::Colour;
use crate::canvas::Rect;

/// How many of the screen's pixels a pixel of a blurred picture is
/// across and down.
pub const COARSE: i32 = 4;

/// The passes of the blur. Three passes of a mean over a row of
/// pixels are near enough to the bell curve a lens blurs by.
const PASSES: i32 = 3;

/// How many pixels each side of a pixel one pass of the blur takes
/// the mean over, in coarse pixels, for a blur of `blur` of the
/// screen's pixels: three such passes spread a point as far as a bell
/// curve whose width is `blur`.
fn span(blur: i32) -> i32 {
    // A mean over `w` pixels has a variance of (w² - 1) / 12, and
    // three passes three times that: w² = 4 * blur² + 1, in coarse
    // pixels.
    let wanted = i64::from(blur) * i64::from(blur) * 4 / i64::from(COARSE * COARSE) + 1;
    let mut width = 1;
    while (width + 2) * (width + 2) <= wanted {
        width += 2;
    }
    ((width - 1) / 2) as i32
}

/// How far from a pixel, in the screen's pixels, what its blurred
/// colour is made of lies at the most, for a blur of `blur`: a
/// picture of what lies beneath a part of a frame is made from the
/// pixels under that part and this many more on every side.
pub fn reach(blur: i32) -> i32 {
    // The passes, the pixel beside the one a place falls in, which its
    // colour is mixed from, and the square a coarse pixel is the mean
    // of.
    (PASSES * span(blur) + 2) * COARSE
}

/// The pixels of a frame's plane that a picture of what lies beneath
/// `strip` of the frame is made from, for a blur of `blur`: the strip
/// and [`reach`] more on every side, and from there out to whole
/// coarse pixels as they are counted from the plane's own corner. The
/// pictures of two strips that meet are then one picture where they
/// meet, and no edge shows between them.
pub fn band(strip: Rect, blur: i32) -> Rect {
    let all = strip.grown(reach(blur));
    let (left, top) = (all.x.div_euclid(COARSE) * COARSE, all.y.div_euclid(COARSE) * COARSE);
    let whole = |length: i32| (length + COARSE - 1).div_euclid(COARSE) * COARSE;
    Rect::new(left, top, whole(all.right() - left), whole(all.bottom() - top))
}

/// A blurred picture of what lies beneath a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beneath {
    /// The rectangle of the frame's plane it is a picture of.
    rect: Rect,
    /// How many coarse pixels it is wide and high.
    size: (usize, usize),
    /// Each coarse pixel's blue, green and red, row after row.
    pixels: Vec<[u8; 3]>,
}

impl Beneath {
    /// A picture that is `colour` everywhere, `saturate` 100ths as
    /// strong and `brighten` 100ths as light: what lies beneath a
    /// frame over the desktop where no window is, and before anything
    /// was seen of what lies beneath it.
    pub fn plain(colour: Colour, saturate: i32, brighten: i32) -> Beneath {
        let pixel = toned([colour.blue, colour.green, colour.red], saturate, brighten);
        Beneath { rect: Rect::new(0, 0, COARSE, COARSE), size: (1, 1), pixels: vec![pixel] }
    }

    /// The picture of `seen`, the pixels of `rect` of the frame's
    /// plane as the screen has them under the frame, a row after
    /// another, each with its red in the third byte from the top, its
    /// green in the second and its blue in the lowest: blurred by
    /// `blur` of those pixels, with its colours `saturate` 100ths as
    /// strong and `brighten` 100ths as light.
    ///
    /// # Panics
    ///
    /// If `seen` is not a pixel for each of `rect`'s.
    pub fn of(rect: Rect, seen: &[u32], blur: i32, saturate: i32, brighten: i32) -> Beneath {
        let (width, height) = (rect.w.max(0) as usize, rect.h.max(0) as usize);
        assert_eq!(seen.len(), width * height, "the pixels of {rect:?}");
        if width == 0 || height == 0 {
            return Beneath::plain(Colour::BLACK, 100, 100);
        }
        let coarse = COARSE as usize;
        let size = (width.div_ceil(coarse), height.div_ceil(coarse));
        let mut pixels = Vec::with_capacity(size.0 * size.1);
        for row in 0..size.1 {
            for column in 0..size.0 {
                pixels.push(mean_of(seen, (width, height), (column * coarse, row * coarse)));
            }
        }
        let span = span(blur) as usize;
        let mut other = vec![[0; 3]; pixels.len()];
        for _ in 0..PASSES {
            smooth(&pixels, &mut other, size, false, span);
            smooth(&other, &mut pixels, size, true, span);
        }
        for pixel in &mut pixels {
            *pixel = toned(*pixel, saturate, brighten);
        }
        Beneath { rect, size, pixels }
    }

    /// The colour at the pixel (`x`, `y`) of the frame's plane: a
    /// coarse pixel's in its middle, and between the middles of four
    /// by how near each is. Outside the picture it is the colour of
    /// the picture's edge.
    pub fn at(&self, x: i32, y: i32) -> Colour {
        // In eighths of a coarse pixel from the middle of the first.
        let part = |at: i32, from: i32, count: usize| {
            let eighths = ((at - from) * 2 + 1 - COARSE) * 8 / (2 * COARSE);
            let last = count as i32 - 1;
            let first = eighths.div_euclid(8);
            (
                first.clamp(0, last) as usize,
                (first + 1).clamp(0, last) as usize,
                eighths - first * 8,
            )
        };
        let (left, right, across) = part(x, self.rect.x, self.size.0);
        let (top, bottom, down) = part(y, self.rect.y, self.size.1);
        let pixel = |column: usize, row: usize| self.pixels[row * self.size.0 + column];
        let corners =
            [pixel(left, top), pixel(right, top), pixel(left, bottom), pixel(right, bottom)];
        let mixed = |part: usize| {
            let of = |corner: usize| i32::from(corners[corner][part]);
            let upper = of(0) * (8 - across) + of(1) * across;
            let lower = of(2) * (8 - across) + of(3) * across;
            ((upper * (8 - down) + lower * down + 32) / 64) as u8
        };
        Colour { blue: mixed(0), green: mixed(1), red: mixed(2), cover: 255 }
    }
}

/// The mean of the square of [`COARSE`] pixels of `seen`, which is
/// `size` wide and high, whose corner is `from`: of as many of them
/// as there are, at the right and the bottom of a picture that is not
/// whole squares.
fn mean_of(seen: &[u32], size: (usize, usize), from: (usize, usize)) -> [u8; 3] {
    let coarse = COARSE as usize;
    let (to_x, to_y) = ((from.0 + coarse).min(size.0), (from.1 + coarse).min(size.1));
    let mut sums = [0_u32; 3];
    for row in from.1..to_y {
        for pixel in &seen[row * size.0 + from.0..row * size.0 + to_x] {
            sums[0] += pixel & 0xff;
            sums[1] += (pixel >> 8) & 0xff;
            sums[2] += (pixel >> 16) & 0xff;
        }
    }
    let count = ((to_x - from.0) * (to_y - from.1)) as u32;
    sums.map(|sum| ((sum + count / 2) / count) as u8)
}

/// One pass of the blur one way: writes to `to` the mean of each
/// pixel of `from` and of the `span` before and after it in its row,
/// or in its column if `down`. The pixels are `size` wide and high.
/// Past the end of a row or a column its last pixel counts again.
fn smooth(from: &[[u8; 3]], to: &mut [[u8; 3]], size: (usize, usize), down: bool, span: usize) {
    let (lines, along) = if down { size } else { (size.1, size.0) };
    let count = (2 * span + 1) as u32;
    for line in 0..lines {
        let at = |place: usize| if down { place * size.0 + line } else { line * size.0 + place };
        let held = |place: isize| from[at(place.clamp(0, along as isize - 1) as usize)];
        let mut sums = [0_u32; 3];
        for place in -(span as isize)..=span as isize {
            let pixel = held(place);
            for (sum, part) in sums.iter_mut().zip(pixel) {
                *sum += u32::from(part);
            }
        }
        for place in 0..along {
            to[at(place)] = sums.map(|sum| ((sum + count / 2) / count) as u8);
            let gone = held(place as isize - span as isize);
            let come = held((place + span + 1) as isize);
            for ((sum, come), gone) in sums.iter_mut().zip(come).zip(gone) {
                *sum = *sum + u32::from(come) - u32::from(gone);
            }
        }
    }
}

/// A colour with its distance from its own grey `saturate` 100ths of
/// what it was, and all of it `brighten` 100ths as light.
fn toned([blue, green, red]: [u8; 3], saturate: i32, brighten: i32) -> [u8; 3] {
    // How light the eye takes each part to be, in 1024ths.
    let grey = (i32::from(red) * 218 + i32::from(green) * 732 + i32::from(blue) * 74) / 1024;
    [blue, green, red].map(|part| {
        let strong = grey + (i32::from(part) - grey) * saturate / 100;
        (strong * brighten / 100).clamp(0, 255) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(red: u32, green: u32, blue: u32) -> u32 {
        0xff00_0000 | red << 16 | green << 8 | blue
    }

    #[test]
    fn one_colour_blurred_is_that_colour_everywhere() {
        let rect = Rect::new(-8, -8, 50, 30);
        let seen = vec![rgb(40, 90, 200); 50 * 30];
        let beneath = Beneath::of(rect, &seen, 22, 100, 100);
        for (x, y) in [(-8, -8), (0, 0), (17, 9), (41, 21), (500, -500)] {
            let Colour { red, green, blue, cover } = beneath.at(x, y);
            assert_eq!((red, green, blue, cover), (40, 90, 200, 255), "({x}, {y})");
        }
        let plain = Beneath::plain(Colour::rgb(0x12_161e), 100, 100);
        assert_eq!(plain.at(123, -4), Colour::rgb(0x12_161e));
    }

    #[test]
    fn an_edge_between_two_colours_is_spread_evenly_to_both_sides() {
        // Black at the left of the middle, white at the right.
        let (width, height) = (400, 40);
        let seen: Vec<u32> = (0..width * height)
            .map(|at| if at % width < width / 2 { rgb(0, 0, 0) } else { rgb(255, 255, 255) })
            .collect();
        let beneath = Beneath::of(Rect::new(0, 0, width, height), &seen, 22, 100, 100);
        let red = |x: i32| i32::from(beneath.at(x, 20).red);
        // The middle is grey, the ends are as they were, and no pixel
        // is darker than the one at its left.
        assert!((120..=135).contains(&red(200)), "{}", red(200));
        assert_eq!((red(100), red(300)), (0, 255));
        for x in 1..400 {
            assert!(red(x) >= red(x - 1), "{x}");
        }
        // As far to one side as to the other: the two sides add up to
        // white.
        for from_middle in [10, 22, 40] {
            let sum = red(200 - from_middle) + red(199 + from_middle);
            assert!((250..=260).contains(&sum), "{from_middle}: {sum}");
        }
        // At the blur's width a third of the way is left.
        assert!((25..=60).contains(&red(178)), "{}", red(178));
        // Nothing further off than the reach has any part in a pixel.
        assert_eq!(red(200 - reach(22)), 0);
        assert_eq!(red(199 + reach(22)), 255);
    }

    #[test]
    fn a_wider_blur_takes_the_mean_over_more_and_none_is_the_picture_made_coarse() {
        assert_eq!([0, 2, 8, 22, 44].map(span), [0, 0, 1, 5, 10]);
        assert_eq!(reach(22), 68);
        // No blur: each coarse pixel is the mean of its square.
        let seen: Vec<u32> =
            (0..64).map(|at| if at % 8 < 4 { rgb(100, 0, 0) } else { rgb(0, 0, 50) }).collect();
        let beneath = Beneath::of(Rect::new(0, 0, 8, 8), &seen, 0, 100, 100);
        assert_eq!((beneath.at(1, 1).red, beneath.at(1, 1).blue), (100, 0));
        assert_eq!((beneath.at(6, 6).red, beneath.at(6, 6).blue), (0, 50));
        // A picture that is not whole squares has the mean of what
        // there is at its right and its bottom.
        let odd = Beneath::of(Rect::new(0, 0, 5, 3), &[rgb(9, 9, 9); 15], 0, 100, 100);
        assert_eq!(odd.at(4, 2).red, 9);
    }

    #[test]
    fn colours_are_made_stronger_and_lighter_by_the_hundredth() {
        let of = |saturate, brighten| toned([200, 100, 40], saturate, brighten);
        assert_eq!(of(100, 100), [200, 100, 40]);
        // Without its colour a pixel is its own grey.
        let grey = of(0, 100);
        assert!(grey[0] == grey[1] && grey[1] == grey[2], "{grey:?}");
        // Stronger: each part further from that grey, on its own side.
        let strong = of(165, 100);
        assert!(strong[0] > 200 && strong[2] < 40, "{strong:?}");
        // Lighter, and never past white.
        assert_eq!(of(100, 110), [220, 110, 44]);
        assert_eq!(toned([250, 250, 250], 100, 130), [255, 255, 255]);
    }
    #[test]
    fn the_pictures_beneath_two_strips_that_meet_are_one_where_they_meet() {
        // A plane of many colours, and two strips that meet at a
        // corner as a frame's top and left strips do.
        let colour = |x: i32, y: i32| {
            let part = |value: i32| value.rem_euclid(256) as u32;
            rgb(part(x * 7 + y * 3), part(x * x / 9 + y), part(y * 5))
        };
        let seen_in = |band: Rect| -> Vec<u32> {
            let places = (0..band.h).flat_map(|y| (0..band.w).map(move |x| (x, y)));
            places.map(|(x, y)| colour(band.x + x, band.y + y)).collect()
        };
        let (top, left) = (Rect::new(0, 0, 331, 36), Rect::new(0, 36, 5, 203));
        for blur in [22, 28, 44] {
            let (over, beside) = (band(top, blur), band(left, blur));
            assert_eq!((over.x % COARSE, over.y % COARSE, over.w % COARSE), (0, 0, 0));
            assert!(over.x <= top.x - reach(blur) && over.bottom() >= top.bottom() + reach(blur));
            // Each strip's picture is, in the strip, the picture made
            // from far more of the plane: so the two are one picture,
            // and nothing shows where the strips meet.
            let far = band(Rect::new(-200, -200, 800, 700), blur);
            let whole = Beneath::of(far, &seen_in(far), blur, 165, 110);
            for (strip, band) in [(top, over), (left, beside)] {
                let own = Beneath::of(band, &seen_in(band), blur, 165, 110);
                for y in strip.y..strip.bottom() {
                    for x in strip.x..strip.right() {
                        assert_eq!(own.at(x, y), whole.at(x, y), "blur {blur} at ({x}, {y})");
                    }
                }
            }
        }
    }
}
