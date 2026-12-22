// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pill that names an AI client that acts for the person (ADR 1049):
//! on the title bar of a window it acts in, and by itself in a corner of a
//! screen.
//!
//! It is the AI client's sign and its name, always the two together, in a
//! frame of the accent; in high contrast, of the words' color and wider.

use crate::canvas::{Canvas, Rect, all_round};
use crate::consent::{Icon, icons};
use crate::letters::{Face, Letters, fitted, middle};
use crate::theme::Theme;

/// Where a pill stands, which says how large it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// On a title bar.
    OnBar,
    /// By itself, where it is pressed.
    Alone,
}

/// The parts of a pill, from its left.
struct Parts {
    face: Face,
    /// The width of its frame, and of its sign.
    line: i32,
    sign: i32,
    /// The room at each end, and between the sign and the name.
    aside: i32,
    gap: i32,
    height: i32,
}

impl Parts {
    fn of(theme: &Theme, letters: &dyn Letters, stands: Stands) -> Parts {
        let line = theme.hairline * if theme.consent.contrast { 2 } else { 1 };
        let (aside, above) = theme.elevated.word_room;
        let face = match stands {
            Stands::OnBar => theme.text.word_face(),
            Stands::Alone => theme.text.menu_face(),
        };
        let rows = letters.rows(face) + 2 * (above + line);
        let height = match stands {
            Stands::OnBar => rows,
            // As high as a line of a menu, which a finger or an unsteady
            // hand finds.
            Stands::Alone => rows.max(theme.panel.row),
        };
        let sign = height - 2 * (above + line);
        Parts { face, line, sign: sign.min(letters.rows(face)), aside, gap: aside, height }
    }

    /// The width of all but the name.
    fn beside(&self) -> i32 {
        2 * (self.line + self.aside) + self.sign + self.gap
    }
}

/// How large the pill that names `name` is, in no more than `room`
/// columns: a longer name is cut. None where not even a letter fits.
pub fn size(
    theme: &Theme,
    letters: &dyn Letters,
    stands: Stands,
    name: &str,
    room: i32,
) -> Option<(i32, i32)> {
    let parts = Parts::of(theme, letters, stands);
    let shown = fitted(letters, parts.face, room - parts.beside(), name)?;
    Some((parts.beside() + letters.width(parts.face, &shown), parts.height))
}

/// Draws the pill that names `name` in `at`, as large as [`size`] says.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    stands: Stands,
    name: &str,
    at: Rect,
    canvas: &mut Canvas<'_>,
) {
    let colors = &theme.consent;
    let parts = Parts::of(theme, letters, stands);
    let frame = if colors.contrast { colors.text } else { colors.accent };
    canvas.round(at, all_round(at.h / 2), |_| frame);
    let inside = at.grown(-parts.line);
    canvas.round(inside, all_round(inside.h / 2), |_| colors.background);
    let sign = Rect::new(
        at.x + parts.line + parts.aside,
        at.y + (at.h - parts.sign) / 2,
        parts.sign,
        parts.sign,
    );
    icons::draw(canvas, theme, Icon::Client, sign);
    let from = sign.right() + parts.gap;
    let room = inside.right() - parts.aside - from;
    if let Some(shown) = fitted(letters, parts.face, room, name) {
        let row = middle(letters, parts.face, at.y, at.h);
        letters.write(canvas, (from, row), parts.face, &shown, colors.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::PIXEL;
    use crate::consent::tests::themes;
    use crate::letters::Fixed;

    fn drawn(theme: &Theme, stands: Stands, name: &str, room: i32) -> Option<(Rect, Vec<u8>)> {
        let letters = Fixed::new();
        let (width, height) = size(theme, &letters, stands, name, room)?;
        let at = Rect::new(0, 0, width, height);
        let mut pixels = vec![0; Canvas::bytes_of(&at)];
        draw(theme, &letters, stands, name, at, &mut Canvas::over(at, &mut pixels));
        Some((at, pixels))
    }

    #[test]
    fn a_long_name_is_cut_to_the_room_and_none_is_written_in_too_little() {
        let theme = Theme::basic();
        let (whole, _) = drawn(&theme, Stands::OnBar, "Assistant", 1000).unwrap();
        let (cut, _) = drawn(&theme, Stands::OnBar, "Assistant", whole.w - 1).unwrap();
        assert!(cut.w < whole.w && cut.h == whole.h, "{cut:?} of {whole:?}");
        assert!(drawn(&theme, Stands::OnBar, "Assistant", 30).is_none());
        // One by itself is pressed, and is as high as a line of a menu.
        let (alone, _) = drawn(&theme, Stands::Alone, "Assistant", 1000).unwrap();
        assert!(alone.h >= theme.panel.row && whole.h < theme.bar);
    }

    #[test]
    fn the_pill_covers_what_is_under_it_in_a_frame_of_its_own() {
        for theme in themes() {
            let (at, pixels) = drawn(&theme, Stands::OnBar, "Assistant", 1000).unwrap();
            let pixel = |x: i32, y: i32| {
                let index = (y * at.w + x) as usize * PIXEL;
                let [blue, green, red, cover] = pixels[index..index + PIXEL].try_into().unwrap();
                [red, green, blue, cover]
            };
            let frame =
                if theme.consent.contrast { theme.consent.text } else { theme.consent.accent };
            assert_eq!(pixel(at.w / 2, 0), [frame.red, frame.green, frame.blue, 255]);
            assert!(
                (1..at.w - 1)
                    .all(|x| (x < at.h / 2 || x > at.w - at.h / 2) || pixel(x, at.h / 2)[3] == 255)
            );
        }
    }
}
