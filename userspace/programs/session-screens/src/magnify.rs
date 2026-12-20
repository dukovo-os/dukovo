// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The magnifier: a picture shown twice as large around a point.
//!
//! The function is pure: it reads a picture of B, G, R, A bytes and
//! gives another of the same size, so that sessiond(8) runs the same
//! code over what it drew in every screen of its own, and a host test
//! can say what the magnified screen shows. Where the shown area lies
//! is the one place to look when the magnified screen is off by a
//! pixel.

/// The bytes of a pixel.
const PIXEL: usize = 4;

/// The picture `pixels`, `size` wide and high, with each pixel of the
/// area around `focus` shown as a block of 2 by 2, in a picture of the
/// same size.
///
/// The area is half the picture's width and height (the larger half
/// where the size is odd), centered on `focus` and moved as far as it
/// takes to stay inside the picture, so that a focus at a corner shows
/// the corner and never what lies beyond the picture.
///
/// # Panics
///
/// If `pixels` is not four bytes for each pixel of `size`.
pub fn magnify(pixels: &[u8], size: (u32, u32), focus: (i32, i32)) -> Vec<u8> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    assert_eq!(pixels.len(), width * height * PIXEL, "pixels of {size:?}");
    let left = area_start(width, focus.0);
    let top = area_start(height, focus.1);
    let mut magnified = Vec::with_capacity(pixels.len());
    for y in 0..height {
        let row = (top + y / 2) * width;
        for x in 0..width {
            let from = (row + left + x / 2) * PIXEL;
            magnified.extend_from_slice(&pixels[from..from + PIXEL]);
        }
    }
    magnified
}

/// The first column (or row) of the area shown, in a picture `extent`
/// pixels across, around the column `focus`.
/// The place in the picture under `at`, a place on the magnified
/// picture that [`magnify`] made of a picture `size` wide and high
/// around `focus`: where a click on the magnified screen lands.
pub fn unmagnified(size: (u32, u32), focus: (i32, i32), at: (i32, i32)) -> (i32, i32) {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let back = |extent: usize, focus: i32, at: i32| {
        let start = area_start(extent, focus) as i32;
        start + at.clamp(0, extent as i32 - 1) / 2
    };
    (back(width, focus.0, at.0), back(height, focus.1, at.1))
}

fn area_start(extent: usize, focus: i32) -> usize {
    let shown = extent.div_ceil(2);
    let wanted = i64::from(focus) - (shown / 2) as i64;
    wanted.clamp(0, (extent - shown) as i64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture whose pixel at (x, y) has x in its blue byte and y in
    /// its green byte.
    fn pattern(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(&[x as u8, y as u8, 7, 255]);
            }
        }
        pixels
    }

    fn at(pixels: &[u8], width: u32, x: u32, y: u32) -> (u8, u8) {
        let from = (y * width + x) as usize * PIXEL;
        (pixels[from], pixels[from + 1])
    }

    #[test]
    fn the_middle_shows_the_area_around_the_focus_twice_as_large() {
        let (width, height) = (20, 10);
        let shown = magnify(&pattern(width, height), (width, height), (10, 5));
        assert_eq!(shown.len(), (width * height) as usize * PIXEL);
        // The area is 10 by 5 from (5, 3): its first pixel fills the
        // top left 2 by 2.
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            assert_eq!(at(&shown, width, x, y), (5, 3));
        }
        assert_eq!(at(&shown, width, 2, 0), (6, 3));
        assert_eq!(at(&shown, width, 0, 2), (5, 4));
        assert_eq!(at(&shown, width, 19, 9), (14, 7));
    }

    #[test]
    fn a_focus_at_a_corner_keeps_the_area_inside_the_picture() {
        let (width, height) = (20, 10);
        let source = pattern(width, height);
        let top_left = magnify(&source, (width, height), (0, 0));
        assert_eq!(at(&top_left, width, 0, 0), (0, 0));
        assert_eq!(at(&top_left, width, 19, 9), (9, 4));
        let bottom_right = magnify(&source, (width, height), (19, 9));
        assert_eq!(at(&bottom_right, width, 0, 0), (10, 5));
        assert_eq!(at(&bottom_right, width, 19, 9), (19, 9));
        // A focus far outside the picture is held to its nearest corner.
        assert_eq!(magnify(&source, (width, height), (-500, 900))[..PIXEL], [0, 5, 7, 255]);
    }

    #[test]
    fn an_odd_size_keeps_its_size_and_shows_the_larger_half() {
        let shown = magnify(&pattern(5, 3), (5, 3), (4, 2));
        assert_eq!(shown.len(), 5 * 3 * PIXEL);
        assert_eq!(at(&shown, 5, 0, 0), (2, 1));
        assert_eq!(at(&shown, 5, 4, 2), (4, 2));
    }

    #[test]
    fn a_picture_with_nothing_in_it_stays_empty() {
        assert!(magnify(&[], (0, 0), (3, 3)).is_empty());
    }

    #[test]
    fn a_click_on_the_magnified_picture_lands_on_the_pixel_it_shows() {
        let size = (8, 6);
        let pixels = pattern(8, 6);
        for focus in [(0, 0), (4, 3), (7, 5), (2, 4)] {
            let magnified = magnify(&pixels, size, focus);
            for (x, y) in [(0, 0), (5, 1), (7, 5), (3, 4)] {
                let (bx, by) = unmagnified(size, focus, (x, y));
                let shown = ((y * 8 + x) * 4) as usize;
                let under = ((by * 8 + bx) * 4) as usize;
                assert_eq!(
                    magnified[shown..shown + 4],
                    pixels[under..under + 4],
                    "{focus:?} {x},{y}"
                );
            }
        }
    }
}
