// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tip windowd shows under a button the pointer rests on: a small
//! box with the name of what the button does (ADR 0874).
//!
//! [`size`] says how large a tip of a name is, and [`draw`] draws it.
//! From the back: the shadow under the box, the line outside the box,
//! the line inside it, the fill, the name. Where a tip shows, and when,
//! is windowd's to know.

use crate::canvas::{Canvas, Rect, all_round};
use crate::letters::Letters;
use crate::panel::{cast, with_shadow};
use crate::theme::Theme;

/// The lines around a tip, each a hairline wide: the one outside the
/// box and the one inside.
const LINES: i32 = 2;

/// The width and the height of the tip of `name` written in `letters`,
/// with the rows of its shadow.
pub fn size(theme: &Theme, letters: &dyn Letters, name: &str) -> (i32, i32) {
    let (tip, face) = (&theme.tip, theme.text.tip_face());
    let lines = LINES * theme.hairline;
    let width = letters.width(face, name) + 2 * (lines + tip.room.0);
    let height = letters.rows(face) + 2 * (lines + tip.room.1);
    (width, height + tip.shadow_rows)
}

/// The rectangle the tip of `name` is drawn in, from its box's own top
/// left corner: the box and its shadow, which in a theme read for
/// frames of glass lies on every side of it (ADR 0879).
pub fn bounds(theme: &Theme, letters: &dyn Letters, name: &str) -> Rect {
    let (width, height) = size(theme, letters, name);
    let rows = theme.tip.shadow_rows;
    with_shadow(theme, Rect::new(0, 0, width, height - rows), rows)
}

/// Where the top left corner of a box `size` large goes that is to
/// show `below` the rectangle `button`, both on a desktop of which
/// `screen` is one screen: in the middle of the button's width, or as
/// near to that as leaves the box whole on the screen. A box with no
/// room under the button shows as low as the screen lets it.
pub fn under(size: (i32, i32), button: Rect, below: i32, screen: Rect) -> (i32, i32) {
    let within = |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
    let (x, y) = (button.x + (button.w - size.0) / 2, button.bottom() + below);
    (within(x, size.0, screen.x, screen.w), within(y, size.1, screen.y, screen.h))
}

/// Draws the tip of `name`, written in `letters`, on a canvas of its
/// [`bounds`]. What the canvas held is gone.
pub fn draw(theme: &Theme, letters: &dyn Letters, name: &str, canvas: &mut Canvas<'_>) {
    let (tip, face) = (&theme.tip, theme.text.tip_face());
    let (width, height) = size(theme, letters, name);
    let around = Rect::new(0, 0, width, height - tip.shadow_rows);
    let (line, lines) = (theme.hairline, LINES * theme.hairline);
    canvas.clear();
    cast(theme, around, tip.radius + line, (tip.shadow_rows, tip.shadow), canvas);
    canvas.round(around, all_round(tip.radius + line), |_| tip.outline);
    canvas.round(around.grown(-line), all_round(tip.radius), |_| tip.line);
    canvas.round(around.grown(-lines), all_round(tip.radius - line), |y| {
        tip.fill.at(y - lines, around.h - 2 * lines)
    });
    let at = (lines + tip.room.0, lines + tip.room.1);
    letters.write(canvas, at, face, name, tip.words);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::at;
    use crate::letters::Fixed;

    fn rgb(value: u32) -> [u8; 4] {
        [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]
    }

    #[test]
    fn a_tip_is_a_lined_box_around_its_name_with_a_shadow_under_it() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        // Five letters of 8 by 16, 11 and 4 of room, two lines, and
        // three rows of shadow.
        let (width, height) = size(&theme, &letters, "Close");
        assert_eq!((width, height), (5 * 8 + 2 * 13, 16 + 2 * 6 + 3));
        let rect = Rect::new(0, 0, width, height);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(&theme, &letters, "Close", &mut Canvas::over(rect, &mut pixels));
        let at = |x, y| at(&pixels, rect, x, y);
        // The corners are round: nothing is there.
        assert_eq!(at(0, 0), [0; 4]);
        // The line outside, the line inside, and the fill from its top
        // to its bottom.
        assert_eq!(at(0, 14), rgb(0x00_0000));
        assert_eq!(at(1, 14), rgb(0x3a_5677));
        assert_eq!(at(width / 2, 2), rgb(0x1e_3a5b));
        assert_eq!(at(width / 2, 26), rgb(0x3a_5677));
        assert_eq!(at(width / 2, 27), rgb(0x00_0000));
        // The shadow under the box covers in part.
        let [_, _, _, cover] = at(width / 2, 30);
        assert_eq!(cover, 0x4d);
        // The name, in its colour, inside the room.
        let named =
            |from: i32, to: i32| (from..to).any(|x| (6..22).any(|y| at(x, y) == rgb(0xe8_f0fa)));
        assert!(named(13, width - 13) && !named(2, 13) && !named(width - 13, width - 2));
        // A longer name is a wider tip of the same height.
        let (wider, same) = size(&theme, &letters, "Minimize");
        assert_eq!((wider, same), (width + 3 * 8, height));
    }
    #[test]
    fn on_glass_a_tip_a_panel_and_a_notice_cast_a_soft_shadow_on_every_side() {
        use crate::banner::{self, Banner, Kind, Run};
        use crate::theme::{Chosen, Source};
        let (source, letters) = (Source::built_in(), Fixed::new());
        let theme = source.theme(Chosen { glass: true, ..source.first() });
        let soft = theme.pane.unwrap().boxes;
        // Each is drawn in its box and its shadow's reach around it,
        // which is nothing but in a theme read for frames of glass.
        let (width, height) = size(&theme, &letters, "Close");
        let tip_box = Rect::new(0, 0, width, height - theme.tip.shadow_rows);
        let rect = bounds(&theme, &letters, "Close");
        assert_eq!(rect, soft.around(tip_box));
        let plain = Theme::basic();
        let (width, height) = size(&plain, &letters, "Close");
        assert_eq!(bounds(&plain, &letters, "Close"), Rect::new(0, 0, width, height));
        let line = theme.hairline;
        let panel = Rect::new(0, 0, 300, 120);
        assert_eq!(crate::panel::bounds(&theme, (300, 120)), soft.around(panel.grown(line)));
        let body = [Run::Words("It is ready.")];
        let notice =
            Banner { kind: Kind::Notification, from: "volumed", title: "Done", body: &body };
        let placed = banner::place(&theme, &letters, &notice);
        let around = Rect::new(0, 0, placed.size.0, placed.size.1);
        assert_eq!(placed.bounds, soft.around(around.grown(line)));
        // The tip's shadow is black, darker below the box than above
        // it, less and less of it outwards, and gone at the last pixel.
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(&theme, &letters, "Close", &mut Canvas::over(rect, &mut pixels));
        let at = |x, y| at(&pixels, rect, x, y);
        let middle = tip_box.w / 2;
        let below: Vec<[u8; 4]> = (tip_box.h..rect.bottom()).map(|y| at(middle, y)).collect();
        assert!(below[0][3] > 60, "{:?}", below[0]);
        assert!(below.is_sorted_by(|one, next| one[3] >= next[3]), "{below:?}");
        assert_eq!(below.last().unwrap()[3], 0);
        assert!(below.iter().all(|pixel| pixel[..3] == [0; 3]));
        assert!(at(middle, -2)[3] > 0 && at(middle, -2)[3] < at(middle, tip_box.h + 1)[3]);
        assert!(at(-2, tip_box.h / 2)[3] > 0 && at(tip_box.w + 1, tip_box.h / 2)[3] > 0);
        // The box itself is solid: a tip is read over anything.
        assert_eq!(at(middle, 3)[3], 255);
    }
}
