// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's own icon, which the title bars of its windows show (ADR 1260).
//!
//! It is given in the pixels it shows in, since a picture this small is
//! only sharp when it was drawn for its size. Where one of another size is
//! all there is, [`AppIcon::resized`] stands in for it.

use crate::canvas::{Canvas, PIXEL, Rect};

/// An app's icon, as wide as it is high.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIcon {
    side: i32,
    pixels: Vec<u8>,
}

impl AppIcon {
    /// The icon that is `side` pixels wide and high and has the pixels
    /// `pixels`, row after row, as a canvas holds them: blue, green, red and
    /// cover, with the colors multiplied by the cover. `None` if they are
    /// not as many as that.
    #[must_use]
    pub fn new(side: i32, pixels: Vec<u8>) -> Option<AppIcon> {
        let fits = side > 0 && pixels.len() == Canvas::bytes_of(&Rect::new(0, 0, side, side));
        fits.then_some(AppIcon { side, pixels })
    }

    /// How many pixels it is wide and high.
    #[must_use]
    pub fn side(&self) -> i32 {
        self.side
    }

    /// The icon `side` pixels wide and high: each of them is the mean of
    /// what it covers of this one.
    ///
    /// # Panics
    ///
    /// If `side` is not above 0.
    #[must_use]
    pub fn resized(&self, side: i32) -> AppIcon {
        assert!(side > 0, "an icon {side} pixels wide");
        let from = self.side as usize;
        let to = side as usize;
        // A pixel of this icon is `to` long and one of the other `from`, so
        // that both are as long together and the shares are whole numbers.
        let shares = |at: usize| {
            let (start, end) = (at * from, (at + 1) * from);
            let own = start / to..end.div_ceil(to);
            own.map(move |own| (own, end.min((own + 1) * to) - start.max(own * to)))
        };
        let mean = |x: usize, y: usize, channel: usize| {
            let across = |row: usize| {
                let of = |(column, share)| {
                    share * usize::from(self.pixels[(row * from + column) * PIXEL + channel])
                };
                shares(x).map(of).sum::<usize>()
            };
            let sum: usize = shares(y).map(|(row, share)| share * across(row)).sum();
            ((sum + from * from / 2) / (from * from)) as u8
        };
        let places = (0..to).flat_map(|y| (0..to).map(move |x| (x, y)));
        let pixels = places
            .flat_map(|(x, y)| std::array::from_fn::<u8, PIXEL, _>(|channel| mean(x, y, channel)))
            .collect();
        AppIcon { side, pixels }
    }

    /// Draws it with its top left corner at `at`.
    pub(crate) fn draw(&self, canvas: &mut Canvas<'_>, at: (i32, i32)) {
        canvas.lay(Rect::new(at.0, at.1, self.side, self.side), &self.pixels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An icon whose pixels are gray, as light and as covering as `levels`.
    fn gray(side: i32, levels: &[u8]) -> AppIcon {
        let pixels = levels.iter().flat_map(|&level| [level; PIXEL]).collect();
        AppIcon::new(side, pixels).unwrap()
    }

    #[test]
    fn an_icon_has_as_many_pixels_as_its_side_says() {
        assert_eq!(AppIcon::new(2, vec![0; 16]).map(|icon| icon.side()), Some(2));
        for (side, bytes) in [(2, 15), (2, 20), (0, 0), (-1, 4)] {
            assert_eq!(AppIcon::new(side, vec![0; bytes]), None, "{side} with {bytes} bytes");
        }
    }

    #[test]
    fn an_icon_of_another_size_is_made_of_the_means_of_what_each_pixel_covers() {
        let icon = gray(2, &[0, 200, 100, 40]);
        assert_eq!(icon.resized(2), icon);
        assert_eq!(icon.resized(1), gray(1, &[85]));
        let larger = [0, 0, 200, 200, 0, 0, 200, 200, 100, 100, 40, 40, 100, 100, 40, 40];
        assert_eq!(icon.resized(4), gray(4, &larger));
        // The middle pixels lie half over either neighbor.
        assert_eq!(icon.resized(3), gray(3, &[0, 100, 200, 50, 85, 120, 100, 70, 40]));
    }

    #[test]
    fn an_icon_lies_over_what_is_beneath_it_and_is_cut_at_the_canvas_s_edge() {
        let mut pixels = vec![100; Canvas::bytes_of(&Rect::new(0, 0, 3, 1))];
        let mut canvas = Canvas::over(Rect::new(0, 0, 3, 1), &mut pixels);
        gray(2, &[0, 255, 0, 0]).draw(&mut canvas, (0, 0));
        gray(2, &[0, 0, 0, 51]).draw(&mut canvas, (2, -1));
        assert_eq!(pixels, [[100; 4], [255; 4], [100; 4]].concat());
    }
}
