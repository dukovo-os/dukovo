// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boxes windowd shows over the windows: the window menu and the
//! list of windows.
//!
//! A panel is lines one under another, some set apart by a line across.
//! The line of an elevated program's window has the shield where
//! another has its icon, and the word that says what it is at its end,
//! as the window's frame has them (ADR 0875).
//! [`place`] says how large a panel of given entries is and where each
//! entry lies in it, from the panel's own top left corner; [`draw`]
//! draws it. What a line does when it is chosen is windowd's to know.
//!
//! A theme may give its panels a line outside the box and a shadow
//! under it, as the light scheme does. They lie outside the panel's
//! box: [`bounds`] is the rectangle that holds them, and a canvas of
//! the box alone shows the panel without them. In a theme read for
//! frames of glass the shadow is a soft one, on every side of the box
//! (ADR 0879).

use crate::canvas::{Canvas, Colour, Rect, all_round};
use crate::colour::reads;
use crate::draw::{ADMINISTRATOR, icon, shield, tick};
use crate::letters::{Letters, middle, words};
use crate::menu::{self, Choice};
use crate::theme::Theme;

/// The least contrast the word that marks an elevated window's line
/// has with the line's ground, in tenths: under it, the word is in the
/// colour of a key's name, which the theme has set to read there.
const WORD_READS: u8 = 45;

/// What stands at the left of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Nothing.
    None,
    /// A tick: what the line names is on.
    Tick,
    /// The icon of a window.
    Icon,
    /// The shield of an elevated program's window. The line's end has
    /// the word that says so, where another line has a key's name.
    Shield,
}

/// One entry of a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    /// A line the person can choose, unless it is off.
    Line {
        /// What it says.
        words: &'a str,
        /// The key that does the same, or nothing.
        key: &'a str,
        /// What stands at its left.
        mark: Mark,
        /// Whether it cannot be chosen now.
        off: bool,
    },
    /// A line of a menu, which the person can choose unless it is off. A
    /// panel with one is a menu, and looks as [`crate::menu`] has it.
    Choice(Choice<'a>),
    /// Words to read, which nobody chooses.
    Says(&'a str),
    /// A name, and on a line of its own under it what goes on in that
    /// name, which nobody chooses. Each is cut by itself, and keeps its own
    /// direction.
    Two(&'a str, &'a str),
    /// The room between two groups of lines, with a line across.
    Gap,
}

impl Entry<'_> {
    /// Whether the person can choose the entry.
    pub fn can_be_chosen(&self) -> bool {
        matches!(self, Entry::Line { off: false, .. } | Entry::Choice(Choice { off: false, .. }))
    }
}

/// How large a panel is, and where its entries are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The panel's width and height.
    pub size: (i32, i32),
    /// Each entry's rectangle, in the entries' order.
    pub entries: Vec<Rect>,
}

impl Placed {
    /// The entry the point (`x`, `y`) is in, if any.
    pub fn entry_at(&self, x: i32, y: i32) -> Option<usize> {
        self.entries.iter().position(|entry| entry.contains(x, y))
    }
}

/// The rectangle a box of `size` is drawn in, from the box's own top
/// left corner: the box of a panel or of the picker of layouts, with
/// the line outside it and the rows of its shadow.
pub fn bounds(theme: &Theme, size: (i32, i32)) -> Rect {
    let outside = Rect::new(0, 0, size.0, size.1).grown(theme.hairline);
    with_shadow(theme, outside, theme.panel.shadow_rows)
}

/// The rectangle a panel of `entries`, `width` wide, is drawn in: that of
/// [`bounds`], or, for a menu, its box with a menu's own shadow.
pub fn bounds_of(theme: &Theme, width: i32, entries: &[Entry<'_>]) -> Rect {
    let size = place(theme, width, entries).size;
    if menu::is(entries) { menu::bounds(theme, size) } else { bounds(theme, size) }
}

/// The rectangle around `shape`, which is the box of a panel, a notice
/// or a tip, and the shadow [`cast`] draws for it: the `rows` under
/// it, or in a theme read for frames of glass the soft shadow its
/// boxes cast.
pub(crate) fn with_shadow(theme: &Theme, shape: Rect, rows: i32) -> Rect {
    match &theme.pane {
        Some(pane) => pane.boxes.around(shape),
        None => Rect::new(shape.x, shape.y, shape.w, shape.h + rows),
    }
}

/// Draws the shadow of `shape`, the box of a panel, a notice or a tip
/// whose corners have the radius `radius`: `shape` again in `colour`,
/// `rows` lower, or in a theme read for frames of glass the soft
/// shadow its boxes cast.
pub(crate) fn cast(
    theme: &Theme,
    shape: Rect,
    radius: i32,
    (rows, colour): (i32, Colour),
    canvas: &mut Canvas<'_>,
) {
    match &theme.pane {
        Some(pane) => {
            let (soft, all) = (pane.boxes, canvas.rect());
            canvas.shadow(shape.moved(0, soft.down), radius, soft.blur, soft.colour, all);
        }
        None if rows > 0 => canvas.round(shape.moved(0, rows), all_round(radius), |_| colour),
        None => {}
    }
}

/// Clears `canvas` and draws the box `around` of a panel or of the
/// picker: its shadow, the line outside it, its own line and its fill.
pub(crate) fn boxed(theme: &Theme, around: Rect, canvas: &mut Canvas<'_>) {
    canvas.clear();
    boxed_beside(theme, around, canvas);
}

/// Draws such a box on a canvas that holds others.
pub(crate) fn boxed_beside(theme: &Theme, around: Rect, canvas: &mut Canvas<'_>) {
    let (panel, line) = (&theme.panel, theme.hairline);
    let outside = around.grown(line);
    cast(theme, outside, panel.radius + line, (panel.shadow_rows, panel.shadow), canvas);
    canvas.round(outside, all_round(panel.radius + line), |_| panel.outline);
    canvas.round(around, all_round(panel.radius), |_| panel.line);
    canvas.round(around.grown(-line), all_round(panel.radius - line), |y| {
        panel.fill.at(y - around.y - line, around.h - 2 * line)
    });
}

/// Places `entries` in a panel `width` wide.
pub fn place(theme: &Theme, width: i32, entries: &[Entry<'_>]) -> Placed {
    if menu::is(entries) {
        return menu::place(theme, width, entries);
    }
    let panel = &theme.panel;
    // The line around the panel is a hairline.
    let edge = theme.hairline + panel.padding;
    let mut top = edge;
    let entries = entries
        .iter()
        .map(|entry| {
            let rows = match entry {
                // A panel with a choice is a menu, which is placed above.
                Entry::Line { .. } | Entry::Choice(_) | Entry::Says(_) => panel.row,
                // Two lines of words, with less room between them than
                // two entries have.
                Entry::Two(..) => panel.row * 5 / 3,
                Entry::Gap => panel.gap,
            };
            let rect = Rect::new(edge, top, width - 2 * edge, rows);
            top += rows;
            rect
        })
        .collect();
    Placed { size: (width, top + edge), entries }
}

/// Draws the two lines of an entry at `rect`, one in each half of it.
fn two_lines(
    theme: &Theme,
    letters: &dyn Letters,
    rect: Rect,
    said: [&str; 2],
    canvas: &mut Canvas<'_>,
) {
    let panel = &theme.panel;
    let face = theme.text.menu_face();
    let from = rect.x + panel.indent;
    let room = rect.right() - panel.margin - from;
    let half = rect.h / 2;
    for (line, (said, color)) in said.into_iter().zip([panel.words, panel.key]).enumerate() {
        let row = middle(letters, face, rect.y + line as i32 * half, half);
        words(canvas, letters, (from, row), room, face, said, color, None);
    }
}

/// Draws the panel of `entries`, `width` wide, with the entry `chosen`
/// shown as the one the pointer or the keys are on, where it lies in
/// `canvas`, its words written in `letters`. What the canvas held is
/// gone.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    width: i32,
    entries: &[Entry<'_>],
    chosen: Option<usize>,
    canvas: &mut Canvas<'_>,
) {
    if menu::is(entries) {
        return menu::draw(theme, letters, width, entries, chosen, canvas);
    }
    let (panel, hairline) = (&theme.panel, theme.hairline);
    let placed = place(theme, width, entries);
    let around = Rect::new(0, 0, placed.size.0, placed.size.1);
    boxed(theme, around, canvas);
    let face = theme.text.menu_face();
    for (index, (entry, rect)) in entries.iter().zip(&placed.entries).enumerate() {
        let (said, key, mark, off) = match entry {
            Entry::Line { words, key, mark, off } => (words, *key, *mark, *off),
            Entry::Says(words) => (words, "", Mark::None, false),
            // A panel with one is a menu, which is drawn above.
            Entry::Choice(_) => continue,
            Entry::Two(name, under) => {
                two_lines(theme, letters, *rect, [name, under], canvas);
                continue;
            }
            Entry::Gap => {
                let line = Rect::new(
                    rect.x + panel.gap_inset,
                    rect.y + rect.h / 2,
                    rect.w - 2 * panel.gap_inset,
                    hairline,
                );
                canvas.fill(line, panel.rule);
                continue;
            }
        };
        let lit = chosen == Some(index) && !off;
        if lit {
            canvas.round(*rect, all_round(panel.row_radius), |_| panel.chosen_line);
            let inside = all_round(panel.row_radius - hairline);
            canvas.round(rect.grown(-hairline), inside, |_| panel.chosen);
        }
        let (colour, key_colour) = match (off, chosen == Some(index)) {
            (true, _) => (panel.words_off, panel.key),
            (false, true) => (panel.chosen_words, panel.chosen_key),
            (false, false) => (panel.words, panel.key),
        };
        let room = Rect::new(rect.x, rect.y, panel.indent, rect.h);
        let side = theme.icon_side;
        let pictured = (room.x + (room.w - side) / 2, room.y + (room.h - side) / 2);
        match mark {
            Mark::None => {}
            Mark::Tick => tick(canvas, theme, room, colour),
            Mark::Icon => icon(canvas, theme, pictured),
            Mark::Shield => shield(canvas, theme, pictured, true),
        }
        // What stands at the line's end: a key's name, or the word
        // that marks an elevated window, set as the frame sets it.
        let (end, end_face, end_colour) = match mark {
            Mark::Shield => {
                let under = panel.fill.at(rect.y - hairline, around.h - 2 * hairline);
                let ground = if lit { panel.chosen } else { under };
                let colour = word_on(theme, ground, key_colour);
                (ADMINISTRATOR, theme.text.word_face(), colour)
            }
            _ => (key, face, key_colour),
        };
        let end_width = letters.width(end_face, end);
        let end_from = rect.right() - panel.margin - end_width;
        let end_row = middle(letters, end_face, rect.y, rect.h);
        letters.write(canvas, (end_from, end_row), end_face, end, end_colour);
        let from = rect.x + panel.indent;
        let room = end_from - if end.is_empty() { 0 } else { panel.margin } - from;
        let row = middle(letters, face, rect.y, rect.h);
        words(canvas, letters, (from, row), room, face, said, colour, None);
    }
}

/// The colour the word of an elevated window has on `ground`: its own,
/// or `otherwise` where that would not read there.
fn word_on(theme: &Theme, ground: Colour, otherwise: Colour) -> Colour {
    let word = theme.elevated.word_colour[0];
    if reads(word, ground, WORD_READS) { word } else { otherwise }
}

/// The colour of that word under a tile's picture, on a tile that is
/// lit or on the box's own fill.
pub(crate) fn word_colour(theme: &Theme, lit: bool) -> Colour {
    let panel = &theme.panel;
    let (ground, otherwise) =
        if lit { (panel.chosen, panel.chosen_words) } else { (panel.fill.at(0, 1), panel.words) };
    word_on(theme, ground, otherwise)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::PIXEL;
    use crate::draw::tests::at;

    const MENU: [Entry<'static>; 5] = [
        Entry::Line { words: "Restore", key: "", mark: Mark::None, off: true },
        Entry::Line { words: "Move", key: "", mark: Mark::None, off: false },
        Entry::Gap,
        Entry::Line { words: "Use the full title bar", key: "", mark: Mark::Tick, off: false },
        Entry::Line { words: "Close", key: "Alt+F4", mark: Mark::None, off: false },
    ];

    fn drawn(chosen: Option<usize>) -> (Rect, Vec<u8>) {
        let theme = Theme::basic();
        let placed = place(&theme, 330, &MENU);
        let rect = Rect::new(0, 0, placed.size.0, placed.size.1);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        let letters = &crate::letters::Fixed::new();
        draw(&theme, letters, 330, &MENU, chosen, &mut Canvas::over(rect, &mut pixels));
        (rect, pixels)
    }

    #[test]
    fn words_to_read_look_as_a_line_does_that_nobody_is_on() {
        let theme = Theme::basic();
        let said = "Assistant: reading Notes";
        let line = Entry::Line { words: said, key: "", mark: Mark::None, off: false };
        assert!(line.can_be_chosen() && !Entry::Says(said).can_be_chosen());
        let [as_line, as_words] = [line, Entry::Says(said)].map(|entry| {
            let (width, height) = place(&theme, 330, &[entry]).size;
            let rect = Rect::new(0, 0, width, height);
            let mut pixels = vec![0; Canvas::bytes_of(&rect)];
            let letters = &crate::letters::Fixed::new();
            draw(&theme, letters, 330, &[entry], None, &mut Canvas::over(rect, &mut pixels));
            pixels
        });
        assert!(as_line == as_words);
    }

    #[test]
    fn a_name_and_what_goes_on_in_it_are_two_lines_each_cut_by_itself() {
        let theme = Theme::basic();
        let long = "a long word ".repeat(20);
        let entry = Entry::Two(&long, "reading Notes");
        assert!(!entry.can_be_chosen());
        let placed = place(&theme, 330, &[entry]);
        let rect = Rect::new(0, 0, placed.size.0, placed.size.1);
        let entry_at = placed.entries[0];
        assert_eq!(entry_at.h, 50);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        let letters = &crate::letters::Fixed::new();
        draw(&theme, letters, 330, &[entry], None, &mut Canvas::over(rect, &mut pixels));
        // Each half has words of its own, and neither reaches the edge.
        let has = |from: i32, color: Colour| {
            let color = [color.red, color.green, color.blue, 255];
            (entry_at.x..entry_at.right())
                .any(|x| (from..from + 25).any(|y| at(&pixels, rect, x, y) == color))
        };
        assert!(has(entry_at.y, theme.panel.words));
        assert!(has(entry_at.y + 25, theme.panel.key));
        assert!(!has(entry_at.y + 25, theme.panel.words));
    }

    fn rgb(value: u32) -> [u8; 4] {
        [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]
    }

    #[test]
    fn lines_are_thirty_high_and_a_gap_eleven_inside_the_padding() {
        let placed = place(&Theme::basic(), 330, &MENU);
        assert_eq!(placed.size, (330, 12 + 4 * 30 + 11));
        assert_eq!(placed.entries[0], Rect::new(6, 6, 318, 30));
        assert_eq!(placed.entries[2], Rect::new(6, 66, 318, 11));
        assert_eq!(placed.entries[4], Rect::new(6, 107, 318, 30));
        assert_eq!(placed.entry_at(6, 6), Some(0));
        assert_eq!(placed.entry_at(323, 136), Some(4));
        assert_eq!(placed.entry_at(5, 6), None);
        assert_eq!(placed.entry_at(100, 70), Some(2));
        assert!(!MENU[0].can_be_chosen() && MENU[1].can_be_chosen() && !MENU[2].can_be_chosen());
    }

    #[test]
    fn a_panel_for_a_larger_screen_is_as_much_larger_with_lines_as_much_wider() {
        let (basic, zoom) = (Theme::basic(), crate::Zoom::of(2.0).unwrap());
        let twice = basic.zoomed(zoom);
        let entries = [Entry::Gap, Entry::Gap];
        let (one, two) = (place(&basic, 200, &entries), place(&twice, 400, &entries));
        assert_eq!(two.size, zoom.size(one.size));
        assert_eq!(two.entries[1], zoom.rect(one.entries[1]));
        assert_eq!(bounds(&twice, two.size), zoom.rect(bounds(&basic, one.size)));
        // The line across a gap is two pixels high, and the line
        // around the panel two wide.
        let all = bounds(&twice, two.size);
        let mut pixels = vec![0; Canvas::bytes_of(&all)];
        let letters = &crate::letters::Fixed::new();
        draw(&twice, letters, 400, &entries, None, &mut Canvas::over(all, &mut pixels));
        let at = |x, y| at(&pixels, all, x, y);
        let rule = two.entries[0];
        let middle = rule.y + rule.h / 2;
        let ruled = |y: i32| at(200, y) == at(200, middle);
        assert!(ruled(middle + 1) && !ruled(middle - 1) && !ruled(middle + 2));
        let beside = two.entries[1].y;
        assert_eq!((at(0, beside), at(1, beside)), (at(399, beside), at(398, beside)));
        assert_eq!(at(0, beside), at(1, beside));
        assert_ne!(at(1, beside), at(2, beside));
    }

    #[test]
    fn the_panel_is_a_lined_box_with_its_words() {
        let (rect, pixels) = drawn(None);
        let at = |x, y| at(&pixels, rect, x, y);
        assert_eq!(at(0, 0), [0; 4]);
        assert_eq!(at(0, 70), rgb(0x3a_5677));
        assert_eq!(at(100, 1), rgb(0x1e_3a5b));
        assert_eq!(at(100, 141), rgb(0x17_2e4a));
        assert_eq!(at(100, 142), rgb(0x3a_5677));
        // The line across a gap, in from the sides.
        assert_eq!(at(10, 71), rgb(0x3a_5677));
        assert_ne!(at(9, 71), rgb(0x3a_5677));
        // Words in their colours: a line that is off is greyer, a key
        // greyer than a line.
        let has = |row: usize, colour: u32, from: i32, to: i32| {
            let top = [6, 36, 66, 77, 107][row];
            (from..to).any(|x| (top..top + 30).any(|y| at(x, y) == rgb(colour)))
        };
        assert!(has(0, 0x82_96ae, 40, 100));
        assert!(has(1, 0xe8_f0fa, 40, 100));
        assert!(has(4, 0xa2_b5cc, 260, 314));
        assert!(!has(4, 0xa2_b5cc, 40, 260));
        // The tick is in the room left of the words; no other line has
        // anything there.
        assert!(has(3, 0xe8_f0fa, 6, 40));
        assert!(!has(1, 0xe8_f0fa, 6, 40));
    }

    #[test]
    fn a_light_panel_has_a_line_outside_its_box_and_a_shadow_under_it() {
        use crate::theme::{Chosen, Scheme, Source};
        let source = Source::built_in();
        let light = source.theme(Chosen { scheme: Scheme::Light, ..source.first() });
        let placed = place(&light, 330, &MENU);
        let rect = bounds(&light, placed.size);
        assert_eq!(rect, Rect::new(-1, -1, 332, placed.size.1 + 7));
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        let letters = &crate::letters::Fixed::new();
        draw(&light, letters, 330, &MENU, None, &mut Canvas::over(rect, &mut pixels));
        let at = |x, y| at(&pixels, rect, x, y);
        let last = placed.size.1 - 1;
        assert_eq!(at(-1, 70), rgb(0x5f_7391));
        assert_eq!(at(0, 70), rgb(0xc3_d1e1));
        assert_eq!(at(100, last + 1), rgb(0x5f_7391));
        // Five rows of shadow, which covers in part, and nothing more.
        assert_eq!(at(100, last + 2), [0, 0, 0, 0x29]);
        assert_eq!(at(100, last + 6), [0, 0, 0, 0x29]);
        // The dark scheme's has neither: its bounds are its box and a
        // row around it where nothing is drawn.
        let dark = Theme::basic();
        let rect = bounds(&dark, placed.size);
        assert_eq!(rect, Rect::new(-1, -1, 332, placed.size.1 + 2));
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(&dark, letters, 330, &MENU, None, &mut Canvas::over(rect, &mut pixels));
        assert_eq!(crate::draw::tests::at(&pixels, rect, -1, 70), [0; 4]);
        assert_eq!(crate::draw::tests::at(&pixels, rect, 100, last + 1), [0; 4]);
    }

    #[test]
    fn an_elevated_windows_line_has_the_shield_and_the_word_at_its_end() {
        let list = |mark| {
            let entries = [Entry::Line { words: "Terminal", key: "", mark, off: false }];
            let theme = Theme::basic();
            let placed = place(&theme, 330, &entries);
            let rect = Rect::new(0, 0, placed.size.0, placed.size.1);
            let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
            let letters = &crate::letters::Fixed::new();
            draw(&theme, letters, 330, &entries, None, &mut Canvas::over(rect, &mut pixels));
            (rect, pixels)
        };
        let (rect, own) = list(Mark::Icon);
        let (_, elevated) = list(Mark::Shield);
        let marks = Theme::basic().elevated;
        let has = |pixels: &[u8], colour: crate::Colour, from: i32, to: i32| {
            let colour = [colour.red, colour.green, colour.blue, 255];
            (from..to).any(|x| (6..36).any(|y| at(pixels, rect, x, y) == colour))
        };
        // The shield's fill in the icon's place, and the word in its
        // colour at the line's end; the other line has neither.
        assert!(has(&elevated, marks.shield[0], 6, 40));
        assert!(!has(&own, marks.shield[0], 6, 40));
        let word = marks.word_colour[0];
        // Thirteen letters 8 wide, struck twice, end 10 from the
        // line's own end at 324.
        let from = 314 - 13 * 8 - 2;
        assert!(has(&elevated, word, from, 315));
        assert!(!has(&elevated, word, 40, from));
        assert!(!has(&own, word, 40, 324));
        // The title is the same in both, where the word leaves it room.
        let title = |pixels: &[u8]| has(pixels, Theme::basic().panel.words, 40, 120);
        assert!(title(&own) && title(&elevated));
    }

    #[test]
    fn the_chosen_line_is_lit_and_a_line_that_is_off_is_not() {
        let (rect, plain) = drawn(None);
        let (_, chosen) = drawn(Some(1));
        assert_eq!(at(&chosen, rect, 8, 37 + 14), rgb(0x2b_5c97));
        assert_eq!(at(&chosen, rect, 6, 36 + 14), rgb(0x6c_b2ff));
        let differ = plain
            .as_chunks::<PIXEL>()
            .0
            .iter()
            .zip(chosen.as_chunks::<PIXEL>().0.iter())
            .enumerate()
            .filter(|(_, (one, other))| one != other)
            .map(|(index, _)| index as i32 / 330);
        assert!(differ.clone().count() > 0);
        assert!(differ.into_iter().all(|row| (36..66).contains(&row)));
        let (_, off) = drawn(Some(0));
        assert_eq!(off, plain);
    }
}
