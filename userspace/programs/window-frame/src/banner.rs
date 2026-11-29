// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The banners windowd shows over the windows: a notification
//! (ADR 0845), and the notice that a password is asked for (ADR 0846).
//!
//! A banner is a box with an icon at its left and, beside the icon, who
//! it is from, a title in bold and a body of a few lines. [`place`]
//! says how large a banner is and how its body is cut into lines, from
//! the banner's own top left corner; [`draw`] draws it. Which banners
//! show, where, and for how long is windowd's to know.
//!
//! What is drawn, from the back: the shadow, the black line outside the
//! box, the box with its inner line or its ring and its fill, the icon,
//! the words. The line outside and the shadow lie outside the box, so a
//! banner's pixels are [`Placed::bounds`].

use crate::canvas::{Canvas, Line, Rect, all_round};
use crate::draw::Stroke;
use crate::letters::{Face, Letters, words};
use crate::panel::{cast, with_shadow};
use crate::theme::{self, Theme};

/// What a banner is, which says its colours and its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A notification.
    Notification,
    /// A critical notification, which stays until it is dismissed.
    Critical,
    /// windowd's own notice that a password is asked for.
    Ask,
}

/// A part of a banner's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run<'a> {
    /// Words, which are cut into lines at their spaces; a newline ends
    /// a line.
    Words(&'a str),
    /// The name of a key, which stands in a box of its own.
    Key(&'a str),
}

/// What a banner shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Banner<'a> {
    /// What it is.
    pub kind: Kind,
    /// Who it is from.
    pub from: &'a str,
    /// Its title.
    pub title: &'a str,
    /// Its body.
    pub body: &'a [Run<'a>],
}

/// windowd's notice that a password is asked for at the console's
/// prompt (ADR 0846).
pub const PASSWORD: Banner<'static> = Banner {
    kind: Kind::Ask,
    from: "Dukovo",
    title: "A password is asked for",
    body: &[
        Run::Words("Press"),
        Run::Key("Ctrl"),
        Run::Key("Alt"),
        Run::Key("Delete"),
        Run::Words("to type it at the system's own prompt."),
    ],
};

/// Its notice that the answer to a question is asked for there.
pub const QUESTION: Banner<'static> = Banner {
    kind: Kind::Ask,
    from: "Dukovo",
    title: "An answer is asked for",
    body: &[
        Run::Words("Press"),
        Run::Key("Ctrl"),
        Run::Key("Alt"),
        Run::Key("Delete"),
        Run::Words("to give it at the system's own prompt."),
    ],
};

/// A piece of a line of the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// How far right of the body's left edge it starts.
    pub x: i32,
    /// How wide it is, with the box around the name of a key.
    pub width: i32,
    /// What it says.
    pub words: String,
    /// Whether it names a key.
    pub key: bool,
}

/// How large a banner is, and where its words are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The width and the height of the banner's box.
    pub size: (i32, i32),
    /// Every pixel of the banner, the line outside the box and the
    /// shadow under it too, from the box's top left corner.
    pub bounds: Rect,
    /// The icon's box.
    pub icon: Rect,
    /// Where the words start, and how wide their room is.
    pub words: (i32, i32),
    /// The row the sender's name is written at.
    pub from: i32,
    /// The row the title is written at.
    pub title: i32,
    /// The row each line of the body is written at, and its pieces.
    pub body: Vec<(i32, Vec<Piece>)>,
}

/// The side of the box the icons are given in.
const ICON_BOX: f32 = 22.0;

/// A notification's icon is a box with a tick in it. The box: its left,
/// its top, its width and its height.
const DONE_BOX: (f32, f32, f32, f32) = (2.0, 3.0, 18.0, 16.0);

/// The radius of the box's corners.
const DONE_RADIUS: f32 = 3.0;

/// The tick.
const DONE_TICK: [Stroke; 2] = [((6.5, 11.5), (9.5, 14.5)), ((9.5, 14.5), (15.5, 8.0))];

/// The width of the tick's strokes.
const DONE_STROKE: f32 = 1.8;

/// A critical notification's icon is a triangle with an exclamation
/// mark in it. The triangle's corners.
const WARNING: [(f32, f32); 3] = [(11.0, 2.5), (20.0, 18.5), (2.0, 18.5)];

/// The mark: its line and its dot.
const WARNING_MARK: [Stroke; 2] = [((11.0, 8.5), (11.0, 13.5)), ((11.0, 15.6), (11.0, 17.0))];

/// The widths of the triangle's edge and of the mark's strokes.
const WARNING_STROKES: (f32, f32) = (1.0, 2.0);

/// The notice's icon is a key. Its ring's middle and radius.
const KEY_RING: ((f32, f32), f32) = ((7.5, 11.0), 4.0);

/// The key's shaft and its two teeth.
const KEY_SHAFT: [Stroke; 3] =
    [((11.5, 11.0), (20.5, 11.0)), ((16.5, 11.0), (16.5, 14.5)), ((19.5, 11.0), (19.5, 13.5))];

/// The width of the key's strokes.
const KEY_STROKE: f32 = 2.0;

/// How many straight strokes the key's ring is drawn as.
const RING_STROKES: usize = 24;

impl Piece {
    /// Where the piece ends.
    fn end(&self) -> i32 {
        self.x + self.width
    }
}

/// The lines a body is cut into.
struct Lines<'a> {
    theme: &'a theme::Banner,
    letters: &'a dyn Letters,
    /// How the body's words are set, and the names of keys in it.
    words: Face,
    keys: Face,
    /// The width of the room between two words.
    space: i32,
    /// The lines' room.
    room: i32,
    lines: Vec<Vec<Piece>>,
    /// More was to be written than the lines hold.
    cut: bool,
}

impl Lines<'_> {
    /// A piece that says `words`, at the start of a line.
    fn piece(&mut self, words: &str, key: bool) -> Piece {
        let width = if key {
            self.letters.width(self.keys, words) + 2 * self.theme.key_room.0
        } else {
            self.letters.width(self.words, words)
        };
        Piece { x: 0, width, words: words.to_owned(), key }
    }

    /// Starts a line, if one more may be.
    fn start(&mut self) -> bool {
        self.cut |= self.lines.len() == self.theme.body_lines;
        if !self.cut {
            self.lines.push(Vec::new());
        }
        !self.cut
    }

    /// The first letters of `words` that fit a line, and the rest: at
    /// least one letter, so that a line too narrow for any still ends.
    fn broken<'a>(&mut self, words: &'a str) -> (&'a str, &'a str) {
        let mut fits = words.chars().next().map_or(0, char::len_utf8);
        for (at, letter) in words.char_indices().skip(1) {
            let end = at + letter.len_utf8();
            if self.letters.width(self.words, &words[..end]) > self.room {
                break;
            }
            fits = end;
        }
        words.split_at(fits)
    }

    /// Writes `words` after what the last line holds if they fit there
    /// and `fresh` does not say to start a line, and on a line of their
    /// own otherwise. A word wider than a line goes on over as many
    /// lines as it needs.
    fn put(&mut self, words: &str, key: bool, fresh: bool) {
        if self.cut {
            return;
        }
        let mut piece = self.piece(words, key);
        if let Some(last) = self.lines.last().and_then(|line| line.last())
            && !fresh
        {
            piece.x = last.end() + self.space;
            if piece.end() <= self.room {
                self.lines.last_mut().expect("a line was found").push(piece);
                return;
            }
            piece.x = 0;
        }
        // A line of its own, or the first there is.
        if (self.lines.is_empty() || self.lines.last().is_some_and(|line| !line.is_empty()))
            && !self.start()
        {
            return;
        }
        while !piece.key && piece.width > self.room && piece.words.chars().count() > 1 {
            let (first, rest) = self.broken(&piece.words);
            let (first, rest) = (self.piece(first, false), self.piece(rest, false));
            self.lines.last_mut().expect("a line was started").push(first);
            piece = rest;
            if !self.start() {
                return;
            }
        }
        self.lines.last_mut().expect("a line was started").push(piece);
    }

    /// The lines, the last ending in the letters' cut if more was to
    /// be written: after the last of its pieces that leaves the room.
    fn done(mut self) -> Vec<Vec<Piece>> {
        if !self.cut {
            return self.lines;
        }
        let Some(mut last) = self.lines.pop() else { return self.lines };
        let mut cut = self.piece(self.letters.cut(), false);
        loop {
            cut.x = last.last().map_or(0, Piece::end);
            if cut.end() <= self.room || last.is_empty() {
                last.push(cut);
                break;
            }
            // A letter less of its last words, or its last key.
            match last.pop() {
                Some(piece) if !piece.key && piece.words.chars().count() > 1 => {
                    let mut words = piece.words;
                    words.pop();
                    last.push(Piece { x: piece.x, ..self.piece(&words, false) });
                }
                _ => {}
            }
        }
        self.lines.push(last);
        self.lines
    }
}

/// The lines of `body` in a room `room` wide, written in `letters` as
/// `text` sets a body.
fn lines(theme: &Theme, letters: &dyn Letters, room: i32, body: &[Run<'_>]) -> Vec<Vec<Piece>> {
    let words = theme.text.body_face();
    let space = letters.width(words, " ");
    let mut lines = Lines {
        theme: &theme.banner,
        letters,
        words,
        keys: theme.text.key_face(),
        space,
        room,
        lines: Vec::new(),
        cut: false,
    };
    for run in body {
        match run {
            Run::Key(name) => lines.put(name, true, false),
            Run::Words(words) => {
                for (line, said) in words.split('\n').enumerate() {
                    for (index, word) in said.split_whitespace().enumerate() {
                        lines.put(word, false, line > 0 && index == 0);
                    }
                }
            }
        }
    }
    lines.done()
}

/// Places `banner`, whose words are written in `letters`.
pub fn place(theme: &Theme, letters: &dyn Letters, banner: &Banner<'_>) -> Placed {
    let sizes = &theme.banner;
    let (aside, above, below) = sizes.padding;
    let icon = Rect::new(aside, above + sizes.icon_down, sizes.icon_side, sizes.icon_side);
    let from = icon.right() + sizes.icon_gap;
    let room = sizes.width - aside - from;
    // The words' rows: the sender's name, the title, the body's lines.
    let text = &theme.text;
    let title = above + letters.rows(text.from_face()) + sizes.line_gap;
    let title_end = title + letters.rows(text.notice_title_face());
    let body_from = title_end + sizes.line_gap;
    let rows = letters.rows(text.body_face());
    // Letters that take no rows write nothing.
    let body: Vec<(i32, Vec<Piece>)> = if rows == 0 {
        Vec::new()
    } else {
        lines(theme, letters, room, banner.body)
            .into_iter()
            .enumerate()
            .map(|(index, line)| (body_from + index as i32 * (rows + sizes.body_gap), line))
            .collect()
    };
    let words_end = body.last().map_or(title_end, |(row, _)| row + rows);
    let height = words_end.max(icon.bottom()) + below;
    // The line outside the box is a hairline, and so is the least
    // room kept under it for a shadow.
    let line = theme.hairline;
    let shadow = sizes.shadow_rows.max(line);
    Placed {
        size: (sizes.width, height),
        bounds: with_shadow(
            theme,
            Rect::new(0, 0, sizes.width, height).grown(line),
            shadow - line,
        ),
        icon,
        words: (from, room),
        from: above,
        title,
        body,
    }
}

/// A point of an icon's box in the box `icon`.
fn point(sizes: &theme::Banner, icon: Rect, (x, y): (f32, f32)) -> (f32, f32) {
    let scale = sizes.icon_side as f32 / ICON_BOX;
    (icon.x as f32 + x * scale, icon.y as f32 + y * scale)
}

/// The strokes `strokes` of an icon's box in the box `icon`.
fn strokes(sizes: &theme::Banner, icon: Rect, strokes: &[Stroke]) -> Vec<Line> {
    let line =
        |(from, to): &Stroke| Line { from: point(sizes, icon, *from), to: point(sizes, icon, *to) };
    strokes.iter().map(line).collect()
}

/// Draws the icon of a banner of `kind` in the box `icon`, the edge of
/// a notification's `line` wide.
fn draw_icon(canvas: &mut Canvas<'_>, sizes: &theme::Banner, kind: Kind, icon: Rect, line: i32) {
    let scale = sizes.icon_side as f32 / ICON_BOX;
    match kind {
        Kind::Notification => {
            let [fill, edge, tick] = sizes.icon;
            let scaled = |value: f32| (value * scale).round() as i32;
            let (x, y, w, h) = DONE_BOX;
            let around = Rect::new(icon.x + scaled(x), icon.y + scaled(y), scaled(w), scaled(h));
            let radius = scaled(DONE_RADIUS);
            canvas.round(around, all_round(radius), |_| edge);
            canvas.round(around.grown(-line), all_round((radius - line).max(0)), |_| fill);
            canvas.stroke(&strokes(sizes, icon, &DONE_TICK), DONE_STROKE * scale, tick);
        }
        Kind::Critical => {
            let [fill, edge, mark] = sizes.warning;
            let corners = WARNING.map(|corner| point(sizes, icon, corner));
            canvas.shape(&corners, fill);
            let sides = [0, 1, 2].map(|at| Line { from: corners[at], to: corners[(at + 1) % 3] });
            canvas.stroke(&sides, WARNING_STROKES.0 * scale, edge);
            canvas.stroke(&strokes(sizes, icon, &WARNING_MARK), WARNING_STROKES.1 * scale, mark);
        }
        Kind::Ask => {
            let ((x, y), radius) = KEY_RING;
            let turn = std::f32::consts::TAU / RING_STROKES as f32;
            // Each stroke reaches past its two ends by as much as makes
            // its outer corners meet its neighbours', so the ring has no
            // notch where two strokes join.
            let past = KEY_STROKE / 2.0 * (turn / 2.0).tan();
            let on_ring = |at: usize| {
                let angle = at as f32 * turn;
                (x + radius * angle.cos(), y + radius * angle.sin())
            };
            let mut key: Vec<Line> = (0..RING_STROKES)
                .map(|at| {
                    let (from, to) = (on_ring(at), on_ring(at + 1));
                    let length = (to.0 - from.0).hypot(to.1 - from.1);
                    let along = ((to.0 - from.0) / length * past, (to.1 - from.1) / length * past);
                    Line {
                        from: point(sizes, icon, (from.0 - along.0, from.1 - along.1)),
                        to: point(sizes, icon, (to.0 + along.0, to.1 + along.1)),
                    }
                })
                .collect();
            key.extend(strokes(sizes, icon, &KEY_SHAFT));
            canvas.stroke(&key, KEY_STROKE * scale, sizes.ask_icon);
        }
    }
}

/// Draws `banner` where it lies in `canvas`, whose rectangle is
/// [`Placed::bounds`] for all of it to show, its words written in
/// `letters`. What the canvas held is gone.
pub fn draw(theme: &Theme, letters: &dyn Letters, banner: &Banner<'_>, canvas: &mut Canvas<'_>) {
    let sizes = &theme.banner;
    let placed = place(theme, letters, banner);
    let around = Rect::new(0, 0, placed.size.0, placed.size.1);
    let (radius, line) = (sizes.radius, theme.hairline);
    let (fill, edge, width, from) = match banner.kind {
        Kind::Notification => (sizes.fill, sizes.line, line, sizes.from),
        Kind::Critical => (sizes.fill, sizes.critical_ring, sizes.ring, sizes.from),
        Kind::Ask => (sizes.ask_fill, sizes.ask_ring, sizes.ring, sizes.ask_from),
    };
    canvas.clear();
    cast(theme, around, radius, (sizes.shadow_rows, sizes.shadow), canvas);
    canvas.round(around.grown(line), all_round(radius + line), |_| sizes.outline);
    canvas.round(around, all_round(radius), |_| edge);
    canvas
        .round(around.grown(-width), all_round((radius - width).max(0)), |y| fill.at(y, around.h));
    draw_icon(canvas, sizes, banner.kind, placed.icon, line);

    let text = &theme.text;
    let (left, room) = placed.words;
    words(canvas, letters, (left, placed.from), room, text.from_face(), banner.from, from, None);
    let title = (left, placed.title);
    let face = text.notice_title_face();
    words(canvas, letters, title, room, face, banner.title, sizes.title, None);
    let (aside, above) = sizes.key_room;
    let (body, keys) = (text.body_face(), text.key_face());
    let rows = letters.rows(keys);
    for (row, line) in &placed.body {
        for piece in line {
            let at = (left + piece.x, *row);
            if piece.key {
                let cap = Rect::new(at.0, at.1 - above, piece.width, rows + 2 * above);
                canvas.round(cap, all_round(sizes.key_radius), |_| sizes.key_fill);
                letters.write(canvas, (at.0 + aside, at.1), keys, &piece.words, sizes.key_words);
            } else {
                letters.write(canvas, at, body, &piece.words, sizes.body);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Colour;
    use crate::draw::tests::at;
    use crate::letters::Fixed;

    const BACKUP: Banner<'static> = Banner {
        kind: Kind::Notification,
        from: "backup",
        title: "Backup finished",
        body: &[Run::Words("214 files copied to /shared/backups in 3 minutes.")],
    };

    const FULL: Banner<'static> = Banner {
        kind: Kind::Critical,
        from: "volumed",
        title: "The drive is almost full",
        body: &[Run::Words(
            "/users has 2% of its space left. Free some space, or programs will fail to save.",
        )],
    };

    const ASK: Banner<'static> = Banner {
        kind: Kind::Ask,
        from: "Dukovo",
        title: "A password is asked for",
        body: &[
            Run::Words("Press"),
            Run::Key("Ctrl"),
            Run::Key("Alt"),
            Run::Key("Delete"),
            Run::Words("to type it at the system's own prompt."),
        ],
    };

    fn drawn(banner: &Banner<'_>) -> (Placed, Vec<u8>) {
        let theme = Theme::basic();
        let placed = place(&theme, &Fixed::new(), banner);
        let mut pixels = vec![0x55; Canvas::bytes_of(&placed.bounds)];
        draw(&theme, &Fixed::new(), banner, &mut Canvas::over(placed.bounds, &mut pixels));
        (placed, pixels)
    }

    fn rgb(value: u32) -> [u8; 4] {
        [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]
    }

    /// A colour as a pixel that shows it.
    fn px(colour: Colour) -> [u8; 4] {
        [colour.red, colour.green, colour.blue, colour.cover]
    }

    /// What the lines of a body say, a key's name in brackets, with a
    /// space where two pieces stand apart.
    fn said(placed: &Placed) -> Vec<String> {
        let line = |line: &Vec<Piece>| {
            let mut said = String::new();
            let mut end = 0;
            for piece in line {
                if piece.x > end {
                    said.push(' ');
                }
                if piece.key {
                    said.push_str(&format!("[{}]", piece.words));
                } else {
                    said.push_str(&piece.words);
                }
                end = piece.end();
            }
            said
        };
        placed.body.iter().map(|(_, pieces)| line(pieces)).collect()
    }

    #[test]
    fn a_banner_is_as_wide_as_the_theme_says_and_as_high_as_its_lines() {
        let theme = Theme::basic();
        let placed = place(&theme, &Fixed::new(), &BACKUP);
        // The icon, 12 from it the words, in the room the sides leave.
        assert_eq!(placed.icon, Rect::new(14, 12, 22, 22));
        assert_eq!(placed.words, (48, 310));
        assert_eq!((placed.from, placed.title), (11, 29));
        assert_eq!(said(&placed), ["214 files copied to /shared/backups in", "3 minutes."]);
        assert_eq!(placed.body.iter().map(|(row, _)| *row).collect::<Vec<_>>(), [47, 66]);
        assert_eq!(placed.size, (372, 66 + 16 + 12));
        // The line outside and five rows of shadow.
        assert_eq!(placed.bounds, Rect::new(-1, -1, 374, 94 + 1 + 5));
        // No body: the name and the title.
        let bare = place(&theme, &Fixed::new(), &Banner { body: &[], ..BACKUP });
        assert_eq!((bare.size, bare.body.len()), ((372, 29 + 16 + 12), 0));
    }

    #[test]
    fn a_body_is_cut_into_three_lines_at_its_spaces_and_ends_in_dots_if_it_is_longer() {
        let theme = Theme::basic();
        let placed = place(&theme, &Fixed::new(), &FULL);
        assert_eq!(
            said(&placed),
            [
                "/users has 2% of its space left. Free",
                "some space, or programs will fail to",
                "save."
            ]
        );
        assert_eq!(placed.size.1, 47 + 2 * 19 + 16 + 12);
        // A newline ends a line, and lines with nothing are left out.
        let lines = Banner { body: &[Run::Words("one\n\n  two\nthree four")], ..BACKUP };
        assert_eq!(said(&place(&theme, &Fixed::new(), &lines)), ["one", "two", "three four"]);
        // A fourth line is not shown: the third ends in dots, which
        // take the place of words that would leave them no room.
        let long = "a".repeat(36);
        let text = format!("{long} b\n{long}\n{long} ccc\nfour");
        let cut = place(&theme, &Fixed::new(), &Banner { body: &[Run::Words(&text)], ..BACKUP });
        assert_eq!(said(&cut), [format!("{long} b"), long.clone(), format!("{}...", &long[..35])]);
        let ends: Vec<i32> = cut.body[2].1.iter().map(|piece| piece.x).collect();
        assert_eq!(ends, [0, 35 * 8]);
        // A word wider than a line goes on on the next.
        let wide = "x".repeat(80);
        let broken = place(&theme, &Fixed::new(), &Banner { body: &[Run::Words(&wide)], ..BACKUP });
        assert_eq!(said(&broken), ["x".repeat(38), "x".repeat(38), "x".repeat(4)]);
        let wider = "x".repeat(200);
        let broken =
            place(&theme, &Fixed::new(), &Banner { body: &[Run::Words(&wider)], ..BACKUP });
        assert_eq!(said(&broken)[2], format!("{}...", "x".repeat(35)));
    }

    #[test]
    fn a_notification_is_a_lined_box_with_its_shadow_its_icon_and_its_words() {
        let (placed, pixels) = drawn(&BACKUP);
        let (width, height) = placed.size;
        let at = |x, y| at(&pixels, placed.bounds, x, y);
        // From the outside in: nothing, black, the line, the fill.
        assert_eq!(at(-1, -1), [0; 4]);
        assert_eq!(at(-1, 40), rgb(0));
        assert_eq!(at(0, 40), rgb(0x3a_5677));
        assert_eq!(at(width - 1, 40), rgb(0x3a_5677));
        assert_eq!(at(width, 40), rgb(0));
        assert_eq!(at(100, 0), rgb(0x3a_5677));
        assert_eq!(at(100, 1), px(Theme::basic().banner.fill.at(1, height)));
        assert_eq!(at(100, height - 2), px(Theme::basic().banner.fill.at(height - 2, height)));
        assert_eq!(at(100, height - 1), rgb(0x3a_5677));
        assert_eq!(at(100, height), rgb(0));
        // Under it, black that covers a third, for five rows.
        assert_eq!(at(100, height + 1), [0, 0, 0, 84]);
        assert_eq!(at(100, height + 4), [0, 0, 0, 84]);
        // The icon: a box with a blue edge and a pale tick.
        assert_eq!(at(14 + 2, 12 + 11), rgb(0x6c_b2ff));
        assert_eq!(at(14 + 4, 12 + 5), rgb(0x17_2e4a));
        let has = |colour: u32, from: (i32, i32), to: (i32, i32)| {
            (from.0..to.0).any(|x| (from.1..to.1).any(|y| at(x, y) == rgb(colour)))
        };
        assert!(has(0xe8_f0fa, (14 + 6, 12 + 8), (14 + 16, 12 + 15)));
        // The sender's name, the title and the body, each in its colour
        // on its own rows.
        assert!(has(0xa2_b5cc, (48, 11), (48 + 6 * 8, 27)));
        assert!(!has(0xa2_b5cc, (48 + 6 * 8, 11), (358, 27)));
        assert!(has(0xff_ffff, (48, 29), (48 + 15 * 8 + 1, 45)));
        assert!(!has(0xff_ffff, (48, 45), (358, height)));
        assert!(has(0xd3_deea, (48, 47), (358, 63)));
        assert!(has(0xd3_deea, (48, 66), (48 + 10 * 8, 82)));
        assert!(!has(0xd3_deea, (48 + 10 * 8, 66), (358, 82)));
    }

    #[test]
    fn a_title_is_bold_and_one_too_long_ends_in_dots_inside_the_banner() {
        let count = |pixels: &[u8], placed: &Placed| {
            let mut white = 0;
            for y in placed.title..placed.title + 16 {
                for x in 0..placed.size.0 {
                    white += usize::from(at(pixels, placed.bounds, x, y) == rgb(0xff_ffff));
                }
            }
            white
        };
        // Bold: more of each letter than the same words in the body
        // have.
        let (placed, pixels) = drawn(&Banner { title: "Illllll", body: &[], ..BACKUP });
        let mut plain = vec![0; Canvas::bytes_of(&placed.bounds)];
        let body = Theme::basic().text.body_face();
        let canvas = &mut Canvas::over(placed.bounds, &mut plain);
        Fixed::new().write(canvas, (48, 29), body, "Illllll", Colour::WHITE);
        assert!(count(&pixels, &placed) > count(&plain, &placed));
        // Nothing of a long title or a long name is beyond the room.
        let long = "W".repeat(90);
        let (placed, pixels) = drawn(&Banner { title: &long, from: &long, body: &[], ..BACKUP });
        let fill = |x: i32, y: i32| {
            at(&pixels, placed.bounds, x, y) == px(Theme::basic().banner.fill.at(y, placed.size.1))
        };
        for y in 11..45 {
            assert!((48 + 310..placed.size.0 - 1).all(|x| fill(x, y)), "row {y}");
        }
    }

    #[test]
    fn a_critical_notification_has_a_red_ring_and_a_warning() {
        let (placed, pixels) = drawn(&FULL);
        let at = |x, y| at(&pixels, placed.bounds, x, y);
        assert_eq!(at(-1, 40), rgb(0));
        assert_eq!(at(0, 40), rgb(0xe2_6848));
        assert_eq!(at(1, 40), rgb(0xe2_6848));
        assert_ne!(at(2, 40), rgb(0xe2_6848));
        assert_eq!(at(100, placed.size.1 - 2), rgb(0xe2_6848));
        // The triangle is red inside, with a white mark down its
        // middle.
        assert_eq!(at(14 + 6, 12 + 16), rgb(0xe2_6848));
        assert_eq!(at(14 + 11, 12 + 11), rgb(0xff_ffff));
        assert_eq!(at(14 + 11, 12 + 16), rgb(0xff_ffff));
        // Outside the triangle, the banner's fill.
        assert_ne!(at(14 + 2, 12 + 4), rgb(0xe2_6848));
    }

    #[test]
    fn the_notice_is_cyan_with_a_key_and_the_keys_names_in_boxes() {
        let theme = Theme::basic();
        let (placed, pixels) = drawn(&ASK);
        assert_eq!(
            said(&placed),
            ["Press [Ctrl] [Alt] [Delete] to type it at", "the system's own prompt."]
        );
        let at = |x, y| at(&pixels, placed.bounds, x, y);
        let (width, height) = placed.size;
        assert_eq!(at(0, 40), rgb(0x49_c5d6));
        assert_eq!(at(width - 2, 40), rgb(0x49_c5d6));
        assert_eq!(at(100, 2), px(theme.banner.ask_fill.at(2, height)));
        assert_ne!(theme.banner.ask_fill.at(2, height), theme.banner.fill.at(2, height));
        // The key: its ring is open in the middle, and its shaft runs
        // right from it.
        assert_eq!(at(14 + 3, 12 + 11), rgb(0xbd_ebf2));
        assert_eq!(at(14 + 7, 12 + 11), px(theme.banner.ask_fill.at(12 + 11, height)));
        assert_eq!(at(14 + 15, 12 + 11), rgb(0xbd_ebf2));
        // "Press" is 5 letters, then a space, then the first key's box:
        // 4 letters and 5 at each side, a row above the line and one
        // below it, its letters dark.
        let (row, from) = (placed.body[0].0, 48 + 6 * 8);
        assert_eq!(
            placed.body[0].1[1],
            Piece { x: 6 * 8, width: 4 * 8 + 10, words: "Ctrl".into(), key: true }
        );
        assert_eq!(at(from + 5, row - 1), rgb(0xbd_ebf2));
        assert_eq!(at(from + 5, row + 16), rgb(0xbd_ebf2));
        assert_ne!(at(from + 5, row - 2), rgb(0xbd_ebf2));
        assert_eq!(at(from + 4 * 8 + 9, row + 8), rgb(0xbd_ebf2));
        assert_ne!(at(from + 4 * 8 + 10, row + 8), rgb(0xbd_ebf2));
        let dark = (from..from + 42).any(|x| (row..row + 16).any(|y| at(x, y) == rgb(0x06_262c)));
        assert!(dark);
        // The next key starts a letter's width after it.
        assert_eq!(placed.body[0].1[2].x, 6 * 8 + 4 * 8 + 10 + 8);
        // The name is in the notice's own colour.
        let named = (48..48 + 6 * 8).any(|x| (11..27).any(|y| at(x, y) == rgb(0xa9_dde5)));
        assert!(named);
    }
}
