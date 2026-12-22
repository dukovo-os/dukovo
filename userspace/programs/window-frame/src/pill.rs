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

/// Whom a pill names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Who<'a> {
    /// The AI client's name.
    pub name: &'a str,
    /// How many more act beside it.
    pub more: usize,
}

impl Who<'_> {
    /// What follows the name, which is never cut.
    fn tail(&self) -> String {
        if self.more == 0 { String::new() } else { format!(" and {} more", self.more) }
    }
}

/// How large the pill that names `who` is, in no more than `room` columns:
/// a longer name is cut, and what follows it never is. None where not even
/// a letter of the name fits.
pub fn size(
    theme: &Theme,
    letters: &dyn Letters,
    stands: Stands,
    who: Who<'_>,
    room: i32,
) -> Option<(i32, i32)> {
    let parts = Parts::of(theme, letters, stands);
    let tail = who.tail();
    let tail_width = letters.width(parts.face, &tail);
    let shown = fitted(letters, parts.face, room - parts.beside() - tail_width, who.name)?;
    Some((parts.beside() + letters.width(parts.face, &shown) + tail_width, parts.height))
}

/// How large the pill is that has no room in `room` columns for a letter of
/// the name of `who`: the sign, which always shows, and how many more act
/// if that fits.
pub fn sign_size(
    theme: &Theme,
    letters: &dyn Letters,
    stands: Stands,
    who: Who<'_>,
    room: i32,
) -> (i32, i32) {
    let parts = Parts::of(theme, letters, stands);
    let alone = parts.beside() - parts.gap;
    let tail = who.tail();
    let counted = parts.beside() + letters.width(parts.face, tail.trim_start());
    let width = if who.more > 0 && counted <= room { counted } else { alone };
    (width, parts.height)
}

/// Draws the pill that names `who` in `at`, as large as [`size`] or
/// [`sign_size`] says.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    stands: Stands,
    who: Who<'_>,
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
    let tail = who.tail();
    let name_room = room - letters.width(parts.face, &tail);
    let said = match fitted(letters, parts.face, name_room, who.name) {
        Some(name) => format!("{name}{tail}"),
        None if letters.width(parts.face, tail.trim_start()) <= room => {
            tail.trim_start().to_owned()
        }
        None => return,
    };
    let row = middle(letters, parts.face, at.y, at.h);
    letters.write(canvas, (from, row), parts.face, &said, colors.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::PIXEL;
    use crate::consent::tests::themes;
    use crate::letters::Fixed;

    const ASSISTANT: Who<'static> = Who { name: "Assistant", more: 0 };

    fn drawn(theme: &Theme, stands: Stands, who: Who<'_>, room: i32) -> Option<(Rect, Vec<u8>)> {
        let letters = Fixed::new();
        let (width, height) = size(theme, &letters, stands, who, room)?;
        let at = Rect::new(0, 0, width, height);
        let mut pixels = vec![0; Canvas::bytes_of(&at)];
        draw(theme, &letters, stands, who, at, &mut Canvas::over(at, &mut pixels));
        Some((at, pixels))
    }

    #[test]
    fn a_long_name_is_cut_to_the_room_and_none_is_written_in_too_little() {
        let theme = Theme::basic();
        let (whole, _) = drawn(&theme, Stands::OnBar, ASSISTANT, 1000).unwrap();
        let (cut, _) = drawn(&theme, Stands::OnBar, ASSISTANT, whole.w - 1).unwrap();
        assert!(cut.w < whole.w && cut.h == whole.h, "{cut:?} of {whole:?}");
        assert!(drawn(&theme, Stands::OnBar, ASSISTANT, 30).is_none());
        // One by itself is pressed, and is as high as a line of a menu.
        let (alone, _) = drawn(&theme, Stands::Alone, ASSISTANT, 1000).unwrap();
        assert!(alone.h >= theme.panel.row && whole.h < theme.bar);
    }

    #[test]
    fn the_name_is_cut_before_how_many_more_act_is_and_the_sign_needs_no_letter() {
        let theme = Theme::basic();
        let letters = Fixed::new();
        let who = Who { name: "An assistant with a very long name", more: 3 };
        let size_in = |room| size(&theme, &letters, Stands::Alone, who, room);
        let (width, _) = size_in(200).unwrap();
        let tail = letters.width(theme.text.menu_face(), " and 3 more");
        assert!(width <= 200 && width > tail, "{width}");
        assert_eq!(size_in(tail), None);
        let (counted, _) = sign_size(&theme, &letters, Stands::Alone, who, tail + 60);
        let (sign, height) = sign_size(&theme, &letters, Stands::Alone, who, 0);
        assert!(sign < counted && sign > 0 && height >= theme.panel.row);
    }

    #[test]
    fn the_pill_covers_what_is_under_it_in_a_frame_of_its_own() {
        for theme in themes() {
            let (at, pixels) = drawn(&theme, Stands::OnBar, ASSISTANT, 1000).unwrap();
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
