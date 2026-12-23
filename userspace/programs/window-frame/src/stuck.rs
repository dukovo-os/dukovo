// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The box over a window whose program does not answer: the person waits,
//! or ends the program.
//!
//! It has a title bar with a warning triangle, the window's name and a
//! close button; under it a larger triangle beside what the person can do
//! and how long the program has not answered; and its buttons at the lower
//! right. The colors are those of the cards that ask the person
//! ([`crate::consent`]), and its fill lets nothing through.
//!
//! [`place`] says how large the box is and where each part that can be
//! pressed lies, from the box's own top left corner; [`draw`] draws it.
//! What a press does is windowd's to know.

use crate::canvas::{Canvas, Rect, all_round};
use crate::consent::flow::{self, Line, Piece};
use crate::consent::{self, Icon, Set, button_rows, draw_button, fill_at, focus_ring, radius_of};
use crate::draw::{CLOSE, mark};
use crate::letters::{Face, Letters, fitted, middle, words};
use crate::panel::{cast, with_shadow};
use crate::theme::Theme;

pub use crate::consent::Button;

/// What the title says after the window's name.
const SAID: &str = " is not answering";

/// The size of the theme's body text, in tenths of a point, for which the
/// lengths here are given: they grow with the text.
const BODY: i32 = 135;

/// The box's width in points.
const WIDTH: i32 = 326;

/// The height of the title bar, and the side of the triangle in it.
const BAR: i32 = 34;
const SMALL: i32 = 18;

/// The side of the triangle beside the words.
const LARGE: i32 = 32;

/// The room between the box's edge and its parts, and between a triangle
/// and the words after it.
const ROOM: i32 = 14;
const AFTER: i32 = 12;

/// The width and the height of the close button.
const CROSS: (i32, i32) = (32, 22);

/// What the box says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said<'a> {
    /// The window's name.
    pub name: &'a str,
    /// What the person can do.
    pub what: &'a str,
    /// How long the program has not answered: a quiet line.
    pub since: &'a str,
    /// The buttons, the default first.
    pub buttons: &'a [Button<'a>],
}

/// What of the box can be pressed or has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// The close button.
    Close,
    /// The button of this place.
    Button(usize),
}

/// What the pointer and the keyboard are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    /// What the pointer is on.
    pub hot: Option<Spot>,
    /// What has the keyboard, with the ring that shows it.
    pub keyed: Option<Spot>,
}

/// How large the box is, and where its parts lie, from its own top left
/// corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The box's width and height.
    pub size: (i32, i32),
    /// Where what the person can do is said, and where the quiet line is.
    pub words: [Rect; 2],
    /// The close button.
    pub close: Rect,
    /// The buttons, in their order.
    pub buttons: Vec<Rect>,
}

impl Placed {
    /// What the point (`x`, `y`) is on, if it can be pressed.
    pub fn spot_at(&self, x: i32, y: i32) -> Option<Spot> {
        if self.close.contains(x, y) {
            return Some(Spot::Close);
        }
        self.buttons.iter().position(|rect| rect.contains(x, y)).map(Spot::Button)
    }

    /// Where `spot` lies.
    pub fn rect_of(&self, spot: Spot) -> Option<Rect> {
        match spot {
            Spot::Close => Some(self.close),
            Spot::Button(at) => self.buttons.get(at).copied(),
        }
    }

    /// Every pixel of the box, with the line outside it and its shadow: the
    /// rectangle of a canvas it shows whole in.
    pub fn bounds(&self, theme: &Theme) -> Rect {
        let line = theme.hairline;
        let around = Rect::new(0, 0, self.size.0, self.size.1).grown(line);
        with_shadow(theme, around, theme.banner.shadow_rows.max(line) - line)
    }
}

/// `points` of the box, as large as the theme's text is.
fn long(theme: &Theme, points: i32) -> i32 {
    (points * theme.text.body + BODY / 2) / BODY
}

/// The lines of both texts of the box.
fn lines(set: Set<'_>, said: &Said<'_>) -> [Vec<Line>; 2] {
    let theme = set.theme;
    let from = long(theme, ROOM) + long(theme, LARGE) + long(theme, AFTER);
    let room = long(theme, WIDTH) - from - long(theme, ROOM);
    let of = |text, face, color| {
        flow::wrapped(set.letters, room, &[Piece { text, face, color, underline: false }])
    };
    let colors = theme.consent;
    [of(said.what, set.body(), colors.text), of(said.since, set.small(), colors.muted)]
}

/// Says how large the box of `said` is, its words written in `letters`, and
/// where its parts lie.
pub fn place(theme: &Theme, letters: &dyn Letters, said: &Said<'_>) -> Placed {
    let set = Set { theme, letters };
    let long = |points| long(theme, points);
    let (width, room, bar) = (long(WIDTH), long(ROOM), long(BAR));
    let rows = lines(set, said).map(|lines| lines.iter().map(|line| line.rows).sum::<i32>());
    let from = room + long(LARGE) + long(AFTER);
    let across = width - from - room;
    let what = Rect::new(from, bar + room, across, rows[0]);
    let since = Rect::new(from, what.bottom() + long(6), across, rows[1]);
    let below = since.bottom().max(bar + room + long(LARGE)) + room;
    let (mut buttons, high) = button_rows(set, width, room, said.buttons);
    buttons.iter_mut().for_each(|rect| rect.y += below);
    let cross = (long(CROSS.0), long(CROSS.1));
    let close = Rect::new(width - long(6) - cross.0, (bar - cross.1) / 2, cross.0, cross.1);
    Placed { size: (width, below + high + room), words: [what, since], close, buttons }
}

/// Draws the title bar: the triangle, the name, which is cut before the
/// words after it are, and the close button.
fn draw_bar(set: Set<'_>, said: &Said<'_>, placed: &Placed, hot: bool, canvas: &mut Canvas<'_>) {
    let theme = set.theme;
    let (colors, line) = (theme.consent, theme.hairline);
    let (bar, frame) = (long(theme, BAR), set.frame(1));
    let corner = radius_of(theme) - frame;
    let strip = Rect::new(frame, frame, placed.size.0 - 2 * frame, bar - frame);
    canvas.round(strip, [corner, corner, 0, 0], |_| colors.area);
    canvas.fill(Rect::new(strip.x, bar - line, strip.w, line), colors.area_border);
    let side = long(theme, SMALL);
    let sign = Rect::new(long(theme, ROOM), (bar - side) / 2, side, side);
    consent::icons::draw(canvas, theme, Icon::Warning, sign);

    let face = Face::of(theme.text.body, 700);
    let from = sign.right() + long(theme, 8);
    let room = placed.close.x - long(theme, 6) - from;
    let after = set.letters.width(face, SAID);
    let name = fitted(set.letters, face, room - after, said.name).unwrap_or_default();
    let title = format!("{name}{SAID}");
    let at = (from, middle(set.letters, face, 0, bar));
    words(canvas, set.letters, at, room, face, title.trim_start(), colors.text, None);

    let close = placed.close;
    if hot {
        canvas.round(close, all_round(3 * line), |_| colors.hover_border);
        canvas.round(close.grown(-line), all_round(2 * line), |y| {
            colors.hover[((y - close.y) * 4 / close.h.max(1)).clamp(0, 3) as usize]
        });
    }
    let side = theme.mark_side;
    let at = (close.x + (close.w - side) / 2, close.y + (close.h - side) / 2);
    mark(canvas, theme, (at.0 as f32, at.1 as f32), &CLOSE, colors.text);
}

/// Draws the box of `said` as [`place`] places it, with what `lit` names
/// shown so, where it lies in `canvas`. The canvas's rectangle is
/// [`Placed::bounds`] for all of the box to show. What the canvas held is
/// gone.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    said: &Said<'_>,
    lit: Lit,
    canvas: &mut Canvas<'_>,
) {
    let set = Set { theme, letters };
    let placed = place(theme, letters, said);
    let (colors, line, frame) = (theme.consent, theme.hairline, set.frame(1));
    let around = Rect::new(0, 0, placed.size.0, placed.size.1);
    let radius = radius_of(theme);
    canvas.clear();
    let border = if colors.contrast { colors.text } else { colors.control };
    if !colors.contrast {
        let shadow = (theme.banner.shadow_rows, theme.banner.shadow);
        cast(theme, around.grown(line), radius + line, shadow, canvas);
        canvas.round(around.grown(line), all_round(radius + line), |_| colors.border);
    }
    canvas.round(around, all_round(radius), |_| border);
    canvas.round(around.grown(-frame), all_round(radius - frame), |y| {
        if colors.contrast { colors.background } else { fill_at(theme, around, y) }
    });
    draw_bar(set, said, &placed, lit.hot == Some(Spot::Close), canvas);
    let side = long(theme, LARGE);
    let sign = Rect::new(long(theme, ROOM), placed.words[0].y, side, side);
    consent::icons::draw(canvas, theme, Icon::Warning, sign);
    for (rect, lines) in placed.words.iter().zip(lines(set, said)) {
        let mut y = rect.y;
        for shown in &lines {
            for run in &shown.runs {
                letters.write(canvas, (rect.x + run.x, y), run.face, &run.text, run.color);
            }
            y += shown.rows;
        }
    }
    for (at, (rect, button)) in placed.buttons.iter().zip(said.buttons).enumerate() {
        let hot = lit.hot == Some(Spot::Button(at));
        draw_button(set, *rect, button.words, (at == 0, hot, button.off), canvas);
    }
    if let Some(rect) = lit.keyed.and_then(|spot| placed.rect_of(spot)) {
        focus_ring(set, rect.grown(2 * line), 5 * line, canvas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::at;
    use crate::letters::Fixed;
    use crate::theme::{Chosen, Scheme, Size, Source};

    const BUTTONS: [Button<'static>; 2] =
        [Button { words: "Wait", off: false }, Button { words: "End it", off: false }];

    const SAID: Said<'static> = Said {
        name: "Rubble Rebound",
        what: "You can wait, or end it. Unsaved work in it is lost.",
        since: "It has not answered for 12 seconds.",
        buttons: &BUTTONS,
    };

    fn drawn(theme: &Theme, said: &Said<'_>, lit: Lit) -> (Rect, Vec<u8>) {
        let letters = &Fixed::new();
        let rect = place(theme, letters, said).bounds(theme);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(theme, letters, said, lit, &mut Canvas::over(rect, &mut pixels));
        (rect, pixels)
    }

    #[test]
    fn the_box_is_326_wide_with_its_buttons_at_the_lower_right() {
        let theme = Theme::basic();
        let placed = place(&theme, &Fixed::new(), &SAID);
        assert_eq!(placed.size.0, 326);
        let [wait, end] = placed.buttons[..] else { panic!("{placed:?}") };
        assert!(wait.right() < end.x && wait.y == end.y, "{placed:?}");
        assert_eq!(end.right(), 326 - ROOM);
        assert_eq!(end.bottom(), placed.size.1 - ROOM);
        assert!(placed.words[1].bottom() < wait.y);
        // Everything that can be pressed is found where it lies, and
        // nothing is beside it.
        for spot in [Spot::Close, Spot::Button(0), Spot::Button(1)] {
            let rect = placed.rect_of(spot).unwrap();
            assert_eq!(placed.spot_at(rect.x + rect.w / 2, rect.y + rect.h / 2), Some(spot));
        }
        assert_eq!(placed.spot_at(ROOM, BAR / 2), None);
        assert_eq!(placed.rect_of(Spot::Button(2)), None);
    }

    #[test]
    fn the_box_grows_with_the_text() {
        let sized = Theme::basic().sized(Size::Largest);
        let placed = place(&sized, &Fixed::new(), &SAID);
        assert!((540..=545).contains(&placed.size.0), "{placed:?}");
        assert!(placed.buttons.iter().all(|rect| rect.right() < placed.size.0));
    }

    #[test]
    fn nothing_shows_through_the_box_in_any_scheme() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            for glass in [false, true] {
                let chosen = Chosen { scheme, glass, ..Source::built_in().first() };
                let theme = Source::built_in().theme(chosen);
                let (rect, pixels) = drawn(&theme, &SAID, Lit::default());
                let size = place(&theme, &Fixed::new(), &SAID).size;
                let inner = Rect::new(0, 0, size.0, size.1).grown(-2 * theme.panel.radius);
                for y in inner.y..inner.bottom() {
                    for x in inner.x..inner.right() {
                        assert_eq!(at(&pixels, rect, x, y)[3], 255, "({x}, {y})");
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_name_is_cut_and_what_is_said_of_it_is_not() {
        let theme = Theme::basic();
        let long = "A window with a very long name ".repeat(9);
        let (rect, cut) = drawn(&theme, &Said { name: &long, ..SAID }, Lit::default());
        let close = place(&theme, &Fixed::new(), &SAID).close;
        // The title ends before the close button, which looks as it does
        // beside a short one.
        let (_, short) = drawn(&theme, &SAID, Lit::default());
        for (x, y) in
            (close.y..close.bottom()).flat_map(|y| (close.x..close.right()).map(move |x| (x, y)))
        {
            assert_eq!(at(&cut, rect, x, y), at(&short, rect, x, y), "({x}, {y})");
        }
    }

    #[test]
    fn what_the_pointer_and_the_keys_are_on_shows() {
        let theme = Theme::basic();
        let plain = drawn(&theme, &SAID, Lit::default());
        for spot in [Spot::Close, Spot::Button(0), Spot::Button(1)] {
            for lit in [Lit { hot: Some(spot), keyed: None }, Lit { hot: None, keyed: Some(spot) }]
            {
                assert_ne!(drawn(&theme, &SAID, lit), plain, "{lit:?}");
            }
        }
    }
}
