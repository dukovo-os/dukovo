// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The box over a window whose program does not answer: the person waits,
//! or ends the program.
//!
//! It looks as a window does, with a warning triangle for its icon and a
//! close button alone; in it a larger triangle beside what the person can do
//! and how long the program has not answered; and its buttons in a band at
//! the bottom. The colors of the frame are the theme's for the window a
//! person works in, those within it are of the cards that ask the person
//! ([`crate::consent`]), and nothing shows through it.
//!
//! [`place`] says how large the box is and where each part that can be
//! pressed lies, from the box's own top left corner; [`draw`] draws it.
//! What a press does is windowd's to know.

use crate::canvas::{Canvas, Rect};
use crate::consent::flow::{self, Line, Piece};
use crate::consent::{self, Icon, Set, draw_button, focus_ring};
use crate::draw::{Lit as LitButtons, Look, own_frame, title_before_close};
use crate::layout::{self, Bar, Layout, Shape};
use crate::letters::{Letters, fitted};
use crate::theme::Theme;

pub use crate::consent::Button;

/// What the title says after the window's name.
const SAID: &str = " is not answering";
const PAUSED: &str = " is paused";

/// The box's width, in points as all lengths here: they grow with the text.
const WIDTH: i32 = 418;

/// The least height of what is over the buttons' band.
const LEAST: i32 = 89;

/// Where the triangle is in the content, and its side.
const SIGN: (i32, i32) = (20, 18);
const SIDE: i32 = 30;

/// Where the words begin in the content, and the room right of them and
/// under them.
const WORDS: (i32, i32) = (64, 16);
const ROOM: i32 = 20;

/// The room between what the person can do and the quiet line.
const BETWEEN: i32 = 4;

/// The least width of a button, its height, and the room beside its words.
const BUTTON: (i32, i32) = (72, 23);
const ASIDE: i32 = 13;

/// The room between two buttons, right of the last, and over and under them.
const GAP: i32 = 7;
const RIGHT: i32 = 14;
const OVER: i32 = 9;

/// What the box says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said<'a> {
    /// The window's name.
    pub name: &'a str,
    /// Whether its program was paused, and does not answer for that.
    pub paused: bool,
    /// What the person can do.
    pub what: &'a str,
    /// How long the program has not answered: a quiet line.
    pub since: &'a str,
    /// The buttons, the default first.
    pub buttons: &'a [Button<'a>],
}

impl Said<'_> {
    /// What the title says after the window's name.
    pub fn title(&self) -> &'static str {
        if self.paused { PAUSED } else { SAID }
    }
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
    /// Its frame.
    frame: Layout,
    /// The band its buttons are in.
    band: Rect,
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
    pub fn bounds(&self) -> Rect {
        self.frame.bounds()
    }
}

/// The lines of both texts of the box, in `room` columns.
fn lines(set: Set<'_>, room: i32, said: &Said<'_>) -> [Vec<Line>; 2] {
    let of = |text, face, color| {
        flow::wrapped(set.letters, room, &[Piece { text, face, color, underline: false }])
    };
    let colors = set.theme.consent;
    [of(said.what, set.body(), colors.text), of(said.since, set.small(), colors.muted)]
}

/// Says how large the box of `said` is, its words written in `letters`, and
/// where its parts lie.
pub fn place(theme: &Theme, letters: &dyn Letters, said: &Said<'_>) -> Placed {
    let set = Set { theme, letters };
    let long = |points| theme.points(points);
    let width = long(WIDTH) - 2 * theme.border;
    let room = width - long(WORDS.0) - long(ROOM);
    let rows = lines(set, room, said).map(|lines| lines.iter().map(|line| line.rows).sum());
    let what = Rect::new(long(WORDS.0), long(WORDS.1), room, rows[0]);
    let since = Rect::new(what.x, what.bottom() + long(BETWEEN), room, rows[1]);
    let above = long(LEAST).max(since.bottom() + long(WORDS.1));

    let face = set.body();
    let high = long(BUTTON.1).max(letters.rows(face));
    let top = above + theme.hairline + long(OVER);
    let mut right = width - long(RIGHT);
    let mut buttons: Vec<Rect> = Vec::new();
    for button in said.buttons.iter().rev() {
        let wide = (letters.width(face, button.words) + 2 * long(ASIDE)).max(long(BUTTON.0));
        buttons.insert(0, Rect::new(right - wide, top, wide, high));
        right -= wide + long(GAP);
    }

    let height = top + high + long(OVER);
    let frame = Layout::of(theme, (width, height), Shape::Normal, Bar::Full, None);
    let content = frame.content;
    let within = |rect: Rect| rect.moved(content.x, content.y);
    Placed {
        size: (frame.frame.w, frame.frame.h),
        words: [what, since].map(within),
        close: frame.button(layout::Button::Close),
        buttons: buttons.into_iter().map(within).collect(),
        band: within(Rect::new(0, above, width, height - above)),
        frame,
    }
}

/// Draws the box's frame: the triangle, the title, whose name is cut before
/// the words after it are, and the close button.
fn draw_frame(set: Set<'_>, said: &Said<'_>, placed: &Placed, hot: bool, canvas: &mut Canvas<'_>) {
    let (theme, letters) = (set.theme, set.letters);
    let face = theme.text.title_face();
    let room = title_before_close(theme, &placed.frame).w - letters.width(face, said.title());
    let name = fitted(letters, face, room, said.name).unwrap_or_default();
    let title = format!("{name}{}", said.title());
    let look = Look {
        title: title.trim_start(),
        acting: None,
        active: true,
        icon: None,
        elevated: false,
        developed: false,
        edited: false,
        opens: false,
        kept: false,
        lit: LitButtons::on(hot.then_some(layout::Button::Close)),
        pressed: None,
        tabs: None,
    };
    let sign = |canvas: &mut Canvas<'_>, at| {
        consent::icons::draw(canvas, theme, Icon::Warning, at);
    };
    own_frame(theme, letters, &placed.frame, &look, sign, canvas);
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
    let (colors, line) = (theme.consent, theme.hairline);
    draw_frame(set, said, &placed, lit.hot == Some(Spot::Close), canvas);

    let (content, band) = (placed.frame.content, placed.band);
    canvas.fill(content, colors.background);
    canvas.fill(band, colors.area);
    canvas.fill(Rect::new(band.x, band.y, band.w, line), colors.area_border);
    let (x, y, side) = (theme.points(SIGN.0), theme.points(SIGN.1), theme.points(SIDE));
    let sign = Rect::new(content.x + x, content.y + y, side, side);
    consent::icons::draw(canvas, theme, Icon::Warning, sign);
    for (rect, lines) in placed.words.iter().zip(lines(set, placed.words[0].w, said)) {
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
        paused: false,
        what: "You can wait, or end it. Unsaved work in it is lost.",
        since: "It has not answered for 12 seconds.",
        buttons: &BUTTONS,
    };

    fn drawn(theme: &Theme, said: &Said<'_>, lit: Lit) -> (Rect, Vec<u8>) {
        let letters = &Fixed::new();
        let rect = place(theme, letters, said).bounds();
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(theme, letters, said, lit, &mut Canvas::over(rect, &mut pixels));
        (rect, pixels)
    }

    #[test]
    fn the_box_is_418_wide_with_its_buttons_at_the_lower_right() {
        let theme = Theme::basic();
        let placed = place(&theme, &Fixed::new(), &SAID);
        assert_eq!(placed.size.0, 418);
        let [wait, end] = placed.buttons[..] else { panic!("{placed:?}") };
        assert!(wait.right() < end.x && wait.y == end.y, "{placed:?}");
        assert_eq!(end.right(), 418 - theme.border - RIGHT);
        assert_eq!(end.bottom(), placed.size.1 - theme.border - OVER);
        assert!(placed.words[1].bottom() < placed.band.y && placed.band.y < wait.y);
        // Everything that can be pressed is found where it lies, and
        // nothing is beside it.
        for spot in [Spot::Close, Spot::Button(0), Spot::Button(1)] {
            let rect = placed.rect_of(spot).unwrap();
            assert_eq!(placed.spot_at(rect.x + rect.w / 2, rect.y + rect.h / 2), Some(spot));
        }
        assert_eq!(placed.spot_at(ROOM, theme.bar / 2), None);
        assert_eq!(placed.rect_of(Spot::Button(2)), None);
    }

    #[test]
    fn the_box_grows_with_the_text() {
        let sized = Theme::basic().sized(Size::Largest);
        let placed = place(&sized, &Fixed::new(), &SAID);
        assert!((694..=700).contains(&placed.size.0), "{placed:?}");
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
