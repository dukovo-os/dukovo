// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What lies over the content of a window while a modal dialog of its is
//! to be answered first: a dim of black, or stripes in high contrast,
//! where a dim would not show.

use crate::{Canvas, Colour, Rect, Zoom};

/// How much of the content the dim covers, of 255.
pub const COVER: u8 = 110;

/// How many points apart the stripes are, and how wide each black stripe
/// is.
const EVERY: i32 = 8;
const STRIPE: i32 = 2;

/// Draws the stripes over `rect` for a screen at `zoom`: black ones that
/// run down to the left, each with a white line beside it, so that they
/// show on any content, and leave most of it to be seen between them.
pub fn hatch(canvas: &mut Canvas<'_>, rect: Rect, zoom: Zoom) {
    canvas.clear();
    let every = zoom.pixels(EVERY).max(3);
    let (black, white) = (zoom.pixels(STRIPE).max(1), zoom.pixels(1).max(1));
    for y in rect.y..rect.bottom() {
        let mut x = rect.x - (rect.x + y).rem_euclid(every);
        while x < rect.right() {
            canvas.fill(Rect::new(x, y, black, 1), Colour::BLACK);
            canvas.fill(Rect::new(x + black, y, white, 1), Colour::WHITE);
            x += every;
        }
    }
}
