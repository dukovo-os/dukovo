// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What marks the windows of an app that runs from its developer's folder
//! (ADR 1244): a white wrench on blue in the place of the window's icon,
//! and a word behind its title. windowd draws both and cuts neither, so an
//! app in the making is never taken for the installed one.
//!
//! The desktop's menus and Settings show the same wrench at the corner of
//! such an app's icon, from the system's icon `developing`.

use std::borrow::Cow;

use crate::canvas::{Canvas, Colour, Rect, all_round};
use crate::letters::{Face, Letters, fitted};

/// What stands behind the title, of the developer's own build and of a
/// package that somebody else made: the word that manifest's
/// `FromFolder::mark` puts behind the app's name everywhere else, which a test
/// of windowd holds them to. The games link this crate, and have no use for
/// that one.
pub const WORDS: [&str; 2] = [" (developing)", " (package)"];

/// The side of the box the wrench is given in.
const BOX: f32 = 16.0;

/// The wrench, corner by corner: its jaws, the back of its head, its
/// handle and the head's front.
const WRENCH: [(f32, f32); 23] = [
    (11.9, 4.6),
    (10.2, 6.3),
    (9.2, 6.0),
    (8.9, 5.0),
    (10.6, 3.3),
    (9.53, 3.15),
    (8.48, 3.38),
    (7.58, 3.98),
    (6.98, 4.88),
    (6.74, 5.93),
    (6.9, 7.0),
    (3.6, 10.3),
    (3.3, 11.02),
    (3.45, 11.79),
    (4.01, 12.35),
    (4.78, 12.5),
    (5.5, 12.2),
    (8.8, 8.9),
    (9.91, 8.92),
    (10.94, 8.52),
    (11.75, 7.76),
    (12.21, 6.75),
    (12.27, 5.65),
];

/// The badge's blue at its top and at its bottom, the line around it and
/// the wrench. They are the same in every theme, as an icon's colors are,
/// and the wrench reads on both blues.
const TOP: Colour = Colour::rgb(0x5a_a7f0);
const BOTTOM: Colour = Colour::rgb(0x1f_5fa6);
const LINE: Colour = Colour::rgb(0x0a_2747);

/// Draws the wrench on its badge in the square box `at`.
pub fn badge(canvas: &mut Canvas<'_>, at: Rect) {
    let line = (at.w / 16).max(1);
    let radius = at.w / 4;
    let inner = at.grown(-line);
    canvas.round(at, all_round(radius), |_| LINE);
    canvas.round(inner, all_round((radius - line).max(0)), |y| {
        let share = ((y - inner.y) * 255 / inner.h.max(1)).clamp(0, 255) as u8;
        TOP.towards(BOTTOM, share)
    });
    let scale = at.w as f32 / BOX;
    let point = |(x, y): (f32, f32)| (at.x as f32 + x * scale, at.y as f32 + y * scale);
    canvas.shape(&WRENCH.map(point), Colour::WHITE);
}

/// The title of a window of an app in the making, from the program's own
/// `title`: with `word`, one of [`WORDS`], behind it, in at most `most`
/// bytes, of which the word is never cut.
pub fn titled(title: &str, word: &str, most: usize) -> String {
    let own = &title[..title.floor_char_boundary(most.saturating_sub(word.len()))];
    if own.is_empty() { word.trim_start().into() } else { format!("{own}{word}") }
}

/// `title`, of a window of an app in the making, as it fits in `room`
/// columns in `face`: the program's part is cut and the word behind it
/// stays whole, unless there is no room for the word itself.
pub fn fitted_title<'a>(
    letters: &dyn Letters,
    face: Face,
    room: i32,
    title: &'a str,
) -> Option<Cow<'a, str>> {
    let whole = letters.width(face, title) <= room;
    let parts = WORDS.into_iter().find_map(|word| Some((title.strip_suffix(word)?, word)));
    let Some((own, word)) = parts.filter(|_| !whole) else {
        return fitted(letters, face, room, title);
    };
    match fitted(letters, face, room - letters.width(face, word), own) {
        Some(own) => Some(format!("{own}{word}").into()),
        None => fitted(letters, face, room, word.trim_start()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::Fixed;

    const WORD: &str = WORDS[0];

    /// Letters eight columns wide each, so that room is a count of them.
    fn fits(letters: i32, title: &str) -> Option<String> {
        let face = Face::plain(130);
        fitted_title(&Fixed::new(), face, letters * 8, title).map(Cow::into_owned)
    }

    #[test]
    fn the_word_stands_behind_whatever_the_program_calls_its_window() {
        assert_eq!(titled("Board", WORD, 64), "Board (developing)");
        assert_eq!(titled("Board", WORDS[1], 64), "Board (package)");
        assert_eq!(titled("", WORD, 64), "(developing)");
        // A program that writes the word itself has it twice, not once less.
        assert_eq!(titled("Board (developing)", WORD, 64), "Board (developing) (developing)");
    }

    #[test]
    fn a_long_title_is_cut_before_the_word_at_a_whole_letter() {
        let long = titled(&"\u{e9}".repeat(40), WORD, 33);
        assert_eq!(long, format!("{}{WORD}", "\u{e9}".repeat(10)));
        assert!(long.len() <= 33);
    }

    #[test]
    fn a_narrow_bar_cuts_the_programs_part_and_keeps_the_word() {
        let title = titled("A long name of a board", WORD, 64);
        assert_eq!(fits(64, &title).unwrap(), title);
        let cut = fits(22, &title).unwrap();
        assert!(cut.starts_with("A lo") && cut.ends_with(&format!("...{WORD}")), "{cut}");
        assert!(cut.chars().count() <= 22);
        // Without room for a letter before it, the word stands alone.
        assert_eq!(fits(14, &title).unwrap(), "(developing)");
        assert_eq!(fits(3, &title), None);
        let cut = fits(20, &titled("A long name of a board", WORDS[1], 64)).unwrap();
        assert!(cut.starts_with("A lo") && cut.ends_with("... (package)"), "{cut}");
    }

    #[test]
    fn the_badge_is_a_white_wrench_on_blue_at_every_size() {
        for side in [16, 24, 40] {
            let at = Rect::new(0, 0, side, side);
            let mut pixels = vec![0; Canvas::bytes_of(&at)];
            badge(&mut Canvas::over(at, &mut pixels), at);
            let pixel = |x: i32, y: i32| {
                let from = ((y * side + x) * 4) as usize;
                let [blue, green, red, cover] = pixels[from..from + 4].try_into().unwrap();
                [red, green, blue, cover]
            };
            // On the handle, beside it, between the jaws, and at a corner.
            let part = |x: i32, y: i32| pixel(x * side / 16, y * side / 16);
            assert_eq!(part(6, 9), [255; 4], "{side}");
            for (x, y) in [(3, 4), (11, 4), (12, 12)] {
                let [red, _, blue, cover] = part(x, y);
                assert!(blue > red && cover == 255, "{side}: {x} {y} is {:?}", part(x, y));
            }
            assert_eq!(pixel(0, 0)[3], 0, "its corners are round");
        }
    }
}
