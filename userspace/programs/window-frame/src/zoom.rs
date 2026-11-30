// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How many pixels of a screen a point of the desktop is across.
//!
//! A theme's sizes are in points. A screen shows a point as one pixel,
//! or as more, in quarters up to four (windowd.json(5), `scale`,
//! ADR 0725). What
//! windowd draws for a screen it draws in that screen's pixels, from a
//! theme whose every size is so many pixels ([`Theme::zoomed`],
//! ADR 0878): a line is a whole number of pixels wide wherever it
//! lies, and the letters are shaped for the size they show at.
//!
//! [`Theme::zoomed`]: crate::Theme::zoomed

use crate::Rect;

/// By how much every length of a theme is made larger: so many times
/// it, of so many. A zoom makes pixels of points so, and a person's
/// choice of larger bars and text larger points (ADR 0888).
#[derive(Clone, Copy, Debug)]
pub(crate) struct By {
    times: i32,
    per: i32,
}

impl By {
    /// `times` of `per`, which is no less than one.
    pub(crate) const fn new(times: i32, per: i32) -> By {
        By { times, per }
    }

    /// `length` made larger, to the nearest whole number, a half
    /// upwards: a length that is not nothing stays one at the least.
    pub(crate) const fn of(self, length: i32) -> i32 {
        (length * self.times + self.per / 2).div_euclid(self.per)
    }

    /// The size `(width, height)` made larger.
    pub(crate) const fn size(self, size: (i32, i32)) -> (i32, i32) {
        (self.of(size.0), self.of(size.1))
    }
}

/// How many of a screen's pixels a point of the desktop is across:
/// from 1 to 4, in quarters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Zoom(u32);

impl Default for Zoom {
    fn default() -> Zoom {
        Zoom::ONE
    }
}

impl Zoom {
    /// A point is a pixel.
    pub const ONE: Zoom = Zoom(Zoom::QUARTERS);

    /// The quarters in one.
    const QUARTERS: u32 = 4;

    /// The most a screen zooms: four pixels a point.
    const MOST: u32 = 4 * Zoom::QUARTERS;

    /// The zoom `number`, if a screen can be set to it.
    pub fn of(number: f64) -> Option<Zoom> {
        let quarters = number * f64::from(Zoom::QUARTERS);
        let range = f64::from(Zoom::QUARTERS)..=f64::from(Zoom::MOST);
        let fits = range.contains(&quarters) && quarters.fract() == 0.0;
        fits.then_some(Zoom(quarters as u32))
    }

    /// The zoom nearest to `number`: what is shown `number` pixels to
    /// a point, which need be no zoom of a screen's, is drawn for it.
    pub fn nearest(number: f64) -> Zoom {
        let quarters = (number * f64::from(Zoom::QUARTERS)).round();
        // What is no number is the least.
        Zoom(quarters.max(f64::from(Zoom::QUARTERS)).min(f64::from(Zoom::MOST)) as u32)
    }

    /// The zoom, as a number.
    pub fn number(self) -> f64 {
        f64::from(self.0) / f64::from(Zoom::QUARTERS)
    }

    /// The whole number at or above it, which a program that draws at
    /// whole zooms alone draws at.
    pub const fn whole(self) -> i32 {
        self.0.div_ceil(Zoom::QUARTERS) as i32
    }

    /// Whether it is a whole number.
    pub const fn is_whole(self) -> bool {
        self.0.is_multiple_of(Zoom::QUARTERS)
    }

    /// Whether a point is a pixel.
    pub const fn is_one(self) -> bool {
        self.0 == Zoom::QUARTERS
    }

    /// By how much it makes a length of points larger in pixels.
    pub(crate) const fn by(self) -> By {
        By { times: self.0 as i32, per: Zoom::QUARTERS as i32 }
    }

    /// `points` in pixels, to the nearest pixel, a half upwards. A
    /// length that is not nothing stays a pixel at the least, since
    /// no zoom is under one.
    pub const fn pixels(self, points: i32) -> i32 {
        self.by().of(points)
    }

    /// `rect` in pixels, each of its edges to the nearest pixel, so
    /// that two rectangles that share an edge in points share it in
    /// pixels.
    pub const fn rect(self, rect: Rect) -> Rect {
        let (x, y) = (self.pixels(rect.x), self.pixels(rect.y));
        Rect::new(x, y, self.pixels(rect.x + rect.w) - x, self.pixels(rect.y + rect.h) - y)
    }

    /// The size `(width, height)` in pixels.
    pub const fn size(self, size: (i32, i32)) -> (i32, i32) {
        (self.pixels(size.0), self.pixels(size.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoom(number: f64) -> Zoom {
        Zoom::of(number).expect("a zoom")
    }

    #[test]
    fn a_zoom_is_a_quarter_from_one_to_four() {
        assert_eq!(Zoom::of(1.0), Some(Zoom::ONE));
        assert!(Zoom::ONE.is_one() && Zoom::default().is_one() && !zoom(1.25).is_one());
        assert!((zoom(1.5).number() - 1.5).abs() < f64::EPSILON);
        assert_eq!((zoom(1.25).whole(), zoom(2.0).whole(), zoom(4.0).whole()), (2, 2, 4));
        assert!(zoom(2.0).is_whole() && !zoom(1.75).is_whole());
        for wrong in [0.0, 0.75, 1.1, 4.25, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(Zoom::of(wrong), None, "{wrong}");
        }
        assert!(zoom(1.25) < zoom(1.5));
    }

    #[test]
    fn the_nearest_zoom_to_any_number_is_a_zoom() {
        let nearest = [(2.0, 2.0), (1.6, 1.5), (1.63, 1.75), (3.9, 4.0), (16.0, 4.0), (0.3, 1.0)];
        for (number, is) in nearest {
            assert_eq!(Zoom::nearest(number), zoom(is), "{number}");
        }
        for none in [f64::NAN, f64::NEG_INFINITY] {
            assert_eq!(Zoom::nearest(none), Zoom::ONE);
        }
        assert_eq!(Zoom::nearest(f64::INFINITY), zoom(4.0));
    }

    #[test]
    fn a_length_is_whole_pixels_and_a_line_is_never_nothing() {
        let pixels = |number: f64, points: i32| zoom(number).pixels(points);
        assert_eq!([0, 1, 5, 34].map(|points| pixels(1.0, points)), [0, 1, 5, 34]);
        // A line of one point: one pixel at a quarter more, two from a
        // half more on.
        let widths = [1.25, 1.5, 1.75, 2.0, 2.5, 4.0].map(|number| pixels(number, 1));
        assert_eq!(widths, [1, 2, 2, 2, 3, 4]);
        assert_eq!([1.25, 1.5, 2.0].map(|number| pixels(number, 34)), [43, 51, 68]);
        // A half goes upwards, on either side of nothing.
        assert_eq!((pixels(1.5, 3), pixels(1.5, -3), pixels(1.25, -2)), (5, -4, -2));
    }

    #[test]
    fn rectangles_that_share_an_edge_in_points_share_it_in_pixels() {
        let quarter_more = zoom(1.25);
        let (left, right) = (Rect::new(0, 0, 3, 10), Rect::new(3, 0, 3, 10));
        let (left, right) = (quarter_more.rect(left), quarter_more.rect(right));
        assert_eq!((left.x, left.w, right.x, right.w), (0, 4, 4, 4));
        assert_eq!(left.h, 13);
        assert_eq!(zoom(2.0).rect(Rect::new(-1, -1, 12, 7)), Rect::new(-2, -2, 24, 14));
        assert_eq!(quarter_more.size((320, 241)), (400, 301));
    }
}
