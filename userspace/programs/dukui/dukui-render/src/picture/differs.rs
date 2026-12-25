// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What differs between two pictures, as a person sees it: the pixels that
//! differ near each other are one place, so a word that changed is one place
//! and not each of its letters.

use std::fmt;

use super::Picture;

/// The side of the squares the picture is looked at in. Pixels that differ
/// in two squares that touch are of one place, so what is up to twice this
/// far apart is seen as one change, as the words of a button are.
const SQUARE: u16 = 16;
/// How far the frame around a place stands from it.
const AWAY: u16 = 3;
/// How wide that frame is.
const FRAME: u16 = 2;
/// The color of the frame, which stands out on a light window and on a dark
/// one.
const COLOR: [u8; 3] = [0xe8, 0x96, 0x3c];
/// How much of it lies over the place, of 255.
const OVER: u16 = 56;

/// What differs between a picture as it was and as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Differs {
    /// Where it does, in the picture as it is now, from the top down.
    pub places: Vec<Place>,
    /// The width and the height as they were and as they are now, if they
    /// are not the same.
    pub sizes: Option<[(u16, u16); 2]>,
    /// The part of the pixels that differ, in percent.
    pub percent: f64,
}

/// A part of a picture, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its left edge.
    pub left: u16,
    /// Its top edge.
    pub top: u16,
    /// Its width.
    pub width: u16,
    /// Its height.
    pub height: u16,
}

/// The least and the greatest pixel of a place, both in it.
#[derive(Clone, Copy)]
struct Bounds {
    least: (u16, u16),
    greatest: (u16, u16),
}

impl Bounds {
    fn and(self, other: Bounds) -> Bounds {
        Bounds {
            least: (self.least.0.min(other.least.0), self.least.1.min(other.least.1)),
            greatest: (
                self.greatest.0.max(other.greatest.0),
                self.greatest.1.max(other.greatest.1),
            ),
        }
    }
}

impl Differs {
    /// What differs between `before` and `now`, if anything does. What only
    /// one of them has differs, where they are not of one size.
    #[must_use]
    pub fn between(before: &Picture, now: &Picture) -> Option<Differs> {
        if before == now {
            return None;
        }
        let mut squares = Squares::of(now);
        let mut pixels = 0_u64;
        for y in 0..now.height {
            let (was, is) = (row(before, y), row(now, y));
            if was == is {
                continue;
            }
            for (x, pixel) in (0..now.width).zip(is) {
                if was.get(usize::from(x)) != Some(pixel) {
                    squares.add(x, y);
                    pixels += 1;
                }
            }
        }
        let area = |width: u16, height: u16| u64::from(width) * u64::from(height);
        let both = area(now.width.min(before.width), now.height.min(before.height));
        let gone = area(before.width, before.height) - both;
        let all = area(now.width, now.height) + gone;
        let (was, is) = ((before.width, before.height), (now.width, now.height));
        #[expect(clippy::cast_precision_loss, reason = "far fewer pixels than an f64 counts")]
        let percent = (pixels + gone) as f64 / all as f64 * 100.0;
        Some(Differs { places: squares.places(), sizes: (was != is).then_some([was, is]), percent })
    }

    /// `now`, the picture as it is now, with a frame around each place that
    /// differs.
    #[must_use]
    pub fn shown_on(&self, now: &Picture) -> Picture {
        let mut shown = now.clone();
        for place in &self.places {
            let edge = AWAY + FRAME;
            let (left, top) = (place.left.saturating_sub(edge), place.top.saturating_sub(edge));
            let right = (place.left + place.width).saturating_add(edge).min(now.width);
            let bottom = (place.top + place.height).saturating_add(edge).min(now.height);
            let across = left + FRAME..right.saturating_sub(FRAME);
            let down = top + FRAME..bottom.saturating_sub(FRAME);
            for y in top..bottom {
                for x in left..right {
                    let inside = across.contains(&x) && down.contains(&y);
                    let over = if inside { OVER } else { 255 };
                    let color = [COLOR[0], COLOR[1], COLOR[2], 255];
                    for (to, from) in shown.pixel(x, y).iter_mut().zip(color) {
                        let mixed = u16::from(from) * over + u16::from(*to) * (255 - over);
                        *to = u8::try_from((mixed + 127) / 255).unwrap_or(u8::MAX);
                    }
                }
            }
        }
        shown
    }
}

/// The pixels of row `y` of `picture`, none below its last.
fn row(picture: &Picture, y: u16) -> &[[u8; 4]] {
    let across = usize::from(picture.width);
    let start = usize::from(y) * across;
    picture.data.as_chunks().0.get(start..start + across).unwrap_or_default()
}

/// Says it as the preview window does: "1 place, 0.4 percent".
impl fmt::Display for Differs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some([was, is]) = self.sizes {
            return write!(f, "it is {} by {} and was {} by {}", is.0, is.1, was.0, was.1);
        }
        match self.places.len() {
            1 => f.write_str("1 place, ")?,
            places => write!(f, "{places} places, ")?,
        }
        match self.percent {
            few if few < 0.1 => f.write_str("less than 0.1 percent"),
            some if some < 10.0 => write!(f, "{some:.1} percent"),
            many => write!(f, "{many:.0} percent"),
        }
    }
}

/// A picture in squares, each with what differs in it.
struct Squares {
    columns: usize,
    squares: Vec<Option<Bounds>>,
}

impl Squares {
    fn of(picture: &Picture) -> Squares {
        let columns = usize::from(picture.width.div_ceil(SQUARE));
        let rows = usize::from(picture.height.div_ceil(SQUARE));
        Squares { columns, squares: vec![None; columns * rows] }
    }

    /// The pixel at `x` and `y` differs.
    fn add(&mut self, x: u16, y: u16) {
        let at = usize::from(y / SQUARE) * self.columns + usize::from(x / SQUARE);
        let one = Bounds { least: (x, y), greatest: (x, y) };
        let square = &mut self.squares[at];
        *square = Some(square.map_or(one, |bounds| bounds.and(one)));
    }

    /// The places that the squares with something in them make, each of
    /// squares that touch.
    fn places(mut self) -> Vec<Place> {
        let mut places = Vec::new();
        for first in 0..self.squares.len() {
            let Some(mut bounds) = self.squares[first].take() else { continue };
            let mut next = vec![first];
            while let Some(at) = next.pop() {
                for near in self.near(at) {
                    if let Some(more) = self.squares[near].take() {
                        bounds = bounds.and(more);
                        next.push(near);
                    }
                }
            }
            let (left, top) = bounds.least;
            let (right, bottom) = bounds.greatest;
            places.push(Place { left, top, width: right - left + 1, height: bottom - top + 1 });
        }
        places.sort_by_key(|place| (place.top, place.left));
        places
    }

    /// The squares that touch the one at `at`, by a corner too.
    fn near(&self, at: usize) -> impl Iterator<Item = usize> + use<> {
        let (columns, rows) = (self.columns, self.squares.len() / self.columns);
        let (column, row) = (at % columns, at / columns);
        (row.saturating_sub(1)..(row + 2).min(rows)).flat_map(move |row| {
            (column.saturating_sub(1)..(column + 2).min(columns))
                .map(move |column| row * columns + column)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: u16, height: u16) -> Picture {
        let pixels = usize::from(width) * usize::from(height);
        Picture { width, height, data: [10, 20, 30, 255].repeat(pixels) }
    }

    /// `picture` with other pixels in each of `places`.
    fn changed(picture: &Picture, places: &[Place]) -> Picture {
        let mut changed = picture.clone();
        for place in places {
            for y in place.top..place.top + place.height {
                for x in place.left..place.left + place.width {
                    changed.pixel(x, y)[0] = 200;
                }
            }
        }
        changed
    }

    const fn place(left: u16, top: u16, width: u16, height: u16) -> Place {
        Place { left, top, width, height }
    }

    #[test]
    fn pixels_near_each_other_are_one_place_and_far_ones_are_others() {
        let before = plain(200, 100);
        // Two letters of a word, and a line far below them.
        let now =
            changed(&before, &[place(100, 80, 40, 2), place(20, 10, 6, 9), place(30, 10, 6, 9)]);
        let differs = Differs::between(&before, &now).unwrap();
        assert_eq!(differs.places, [place(20, 10, 16, 9), place(100, 80, 40, 2)]);
        assert_eq!(differs.sizes, None);
        assert!((differs.percent - 0.94).abs() < 1e-9, "{differs:?}");
        assert_eq!(differs.to_string(), "2 places, 0.9 percent");
        assert_eq!(Differs::between(&now, &now.clone()), None);
    }

    #[test]
    fn a_place_goes_on_through_every_square_that_touches() {
        let before = plain(100, 100);
        let steps: Vec<Place> = (0..6).map(|step| place(step * 16, step * 16, 1, 1)).collect();
        let differs = Differs::between(&before, &changed(&before, &steps)).unwrap();
        assert_eq!(differs.places, [place(0, 0, 81, 81)]);
        assert_eq!(differs.to_string(), "1 place, less than 0.1 percent");
    }

    #[test]
    fn a_picture_of_another_size_says_the_sizes_and_shows_what_came() {
        let differs = Differs::between(&plain(40, 30), &plain(50, 30)).unwrap();
        assert_eq!(differs.places, [place(40, 0, 10, 30)]);
        assert_eq!(differs.to_string(), "it is 50 by 30 and was 40 by 30");
        // What went cannot be shown on the picture as it is now.
        let differs = Differs::between(&plain(50, 40), &plain(50, 30)).unwrap();
        assert_eq!((differs.places.len(), differs.percent), (0, 25.0));
        assert!(Differs::between(&plain(0, 0), &plain(20, 1)).is_some());
        assert!(Differs::between(&plain(20, 1), &plain(0, 0)).is_some());
    }

    #[test]
    fn each_place_has_a_frame_around_it_inside_the_picture() {
        let before = plain(60, 40);
        let now = changed(&before, &[place(20, 20, 4, 4), place(56, 0, 4, 2)]);
        let differs = Differs::between(&before, &now).unwrap();
        let mut shown = differs.shown_on(&now);
        let frame = [COLOR[0], COLOR[1], COLOR[2], 255];
        assert_eq!(shown.pixel(15, 15), frame, "the corner of the frame");
        assert_eq!(shown.pixel(28, 28), frame, "the corner across from it");
        assert_eq!(shown.pixel(14, 14), [10, 20, 30, 255], "outside it all is as it was");
        assert_eq!(shown.pixel(18, 18)[0], 59, "inside, some of its color lies over the window");
        assert_eq!(shown.pixel(51, 0), frame, "at the edge the frame is cut");
    }
}
