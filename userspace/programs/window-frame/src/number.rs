// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen's number: large digits on a plate that windowd shows near a
//! bottom corner of the screen for a moment, so that the person can tell
//! the screens apart (`dukovo_screens_v1`).
//!
//! The plate has the line, the ink and the shadow of the [`level`]'s box
//! and its fill made solid: what opens over windows is solid, also
//! where the frames are of glass. [`size`] says how large it is,
//! [`place`] where it goes on a screen and [`draw`] draws it.
//!
//! [`level`]: crate::level

use crate::canvas::{Canvas, Colour, Rect, all_round};
use crate::letters::{Face, Letters, middle};
use crate::panel::{cast, with_shadow};
use crate::theme::Theme;

/// The plate's height, and its least width, in points.
const PLATE: i32 = 96;

/// The size of the digits, in 10ths of a point: a line of them fills
/// most of the plate's height.
const DIGITS: i32 = 640;

/// The least room at each side of the digits, in points.
const ASIDE: i32 = 20;

/// How far in from the edges of the screen's area the plate is, in
/// points.
const INSET: i32 = 24;

/// How the digits are set.
fn face(theme: &Theme) -> Face {
    Face::of(theme.points(DIGITS), 700)
}

/// The width and the height of the plate of `number` written in
/// `letters`, with the rows of its shadow.
pub fn size(theme: &Theme, letters: &dyn Letters, number: u32) -> (i32, i32) {
    let digits = letters.width(face(theme), &number.to_string());
    let height = theme.points(PLATE);
    let width = height.max(digits + 2 * theme.points(ASIDE));
    (width, height + theme.level.shadow_rows)
}

/// The rectangle the plate is drawn in, from its own top left corner:
/// the plate and its shadow.
pub fn bounds(theme: &Theme, letters: &dyn Letters, number: u32) -> Rect {
    let (width, height) = size(theme, letters, number);
    let rows = theme.level.shadow_rows;
    with_shadow(theme, Rect::new(0, 0, width, height - rows), rows)
}

/// Where the top left corner of a plate `size` large goes on `screen`:
/// at the bottom left, or at the bottom right where the desktop is
/// `mirrored`, and whole on the screen.
pub fn place(theme: &Theme, size: (i32, i32), screen: Rect, mirrored: bool) -> (i32, i32) {
    let inset = theme.points(INSET);
    let plate = size.1 - theme.level.shadow_rows;
    let x = if mirrored { screen.right() - inset - size.0 } else { screen.x + inset };
    let y = screen.bottom() - inset - plate;
    let within = |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
    (within(x, size.0, screen.x, screen.w), within(y, size.1, screen.y, screen.h))
}

/// Draws the plate of `number`, written in `letters`, on a canvas of its
/// [`bounds`]. What the canvas held is gone.
pub fn draw(theme: &Theme, letters: &dyn Letters, number: u32, canvas: &mut Canvas<'_>) {
    let level = &theme.level;
    let (width, height) = size(theme, letters, number);
    let around = Rect::new(0, 0, width, height - level.shadow_rows);
    canvas.clear();
    cast(theme, around, level.radius, (level.shadow_rows, level.shadow), canvas);
    canvas.round(around, all_round(level.radius), |y| Colour {
        cover: 255,
        ..level.fill.at(y, around.h)
    });
    canvas.ring(around, level.radius, theme.hairline, level.line);
    let (face, words) = (face(theme), number.to_string());
    let at = ((around.w - letters.width(face, &words)) / 2, middle(letters, face, 0, around.h));
    letters.write(canvas, at, face, &words, level.words);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::at as pixel;
    use crate::letters::Fixed;
    use crate::theme::{Chosen, Scheme, Source};

    fn rgb(Colour { red, green, blue, .. }: Colour) -> [u8; 4] {
        [red, green, blue, 255]
    }

    /// The plate of `number` drawn on a canvas of its bounds.
    fn drawn(theme: &Theme, number: u32) -> (Vec<u8>, Rect) {
        let letters = Fixed::new();
        let rect = bounds(theme, &letters, number);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(theme, &letters, number, &mut Canvas::over(rect, &mut pixels));
        (pixels, rect)
    }

    /// Whether a pixel of `inside` is of the color `color`.
    fn lit(pixels: &[u8], rect: Rect, inside: Rect, color: Colour) -> bool {
        (inside.x..inside.right())
            .any(|x| (inside.y..inside.bottom()).any(|y| pixel(pixels, rect, x, y) == rgb(color)))
    }

    #[test]
    fn the_plate_is_solid_with_the_number_in_its_middle() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let (width, height) = size(&theme, &letters, 2);
        assert_eq!((width, height), (96, 96 + theme.level.shadow_rows));
        let (pixels, rect) = drawn(&theme, 2);
        // The corners are round, the edge is the line, and the level's
        // fill, which lets a little through, covers all here.
        assert_eq!(pixel(&pixels, rect, 0, 0), [0; 4]);
        assert_eq!(pixel(&pixels, rect, 48, 0), rgb(theme.level.line));
        assert_eq!(pixel(&pixels, rect, 48, 4)[3], 255);
        // The digit is 8 by 16 in the consoles' letters.
        let middle = Rect::new(44, 40, 9, 16);
        assert!(lit(&pixels, rect, middle, theme.level.words));
        assert!(!lit(&pixels, rect, Rect::new(8, 8, 30, 80), theme.level.words));
    }

    #[test]
    fn at_high_contrast_the_plate_has_that_scheme_s_colors() {
        let source = Source::built_in();
        let theme = source.theme(Chosen { scheme: Scheme::HighContrast, ..source.first() });
        let (pixels, rect) = drawn(&theme, 1);
        let level = &theme.level;
        assert_eq!(pixel(&pixels, rect, 48, 0), rgb(level.line));
        assert_eq!(pixel(&pixels, rect, 20, 48), rgb(level.fill.at(48, 96)));
        assert!(lit(&pixels, rect, Rect::new(44, 40, 9, 16), level.words));
    }

    #[test]
    fn at_twice_the_zoom_the_plate_and_its_place_are_twice_as_large() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let twice = theme.zoomed(crate::Zoom::of(2.0).unwrap());
        let (width, height) = size(&twice, &letters, 1);
        assert_eq!((width, height - twice.level.shadow_rows), (192, 192));
        let screen = Rect::new(0, 0, 2048, 1536);
        assert_eq!(place(&twice, (width, height), screen, false), (48, 1536 - 48 - 192));
        let (pixels, rect) = drawn(&twice, 1);
        assert_eq!(pixel(&pixels, rect, 96, 1), rgb(twice.level.line));
    }

    #[test]
    fn the_plate_is_in_the_bottom_left_corner_and_in_the_bottom_right_one_mirrored() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let size = size(&theme, &letters, 99);
        let screen = Rect::new(1024, 0, 800, 560);
        let y = 560 - 24 - 96;
        assert_eq!(place(&theme, size, screen, false), (1024 + 24, y));
        assert_eq!(place(&theme, size, screen, true), (1824 - 24 - size.0, y));
    }
}
