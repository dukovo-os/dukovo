// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot menu's picture (ADR 0964, design 3.6.8 and section 12): the
//! locked design's boot screens, drawn from a [`Scene`] into pixels with
//! the letters `ob` drew ([`Sheet`]) and `radix-look`'s colors, glow and
//! mark. No firmware call is made here, so `ob` draws the boot test's
//! reference picture with this code and the program draws the screen.
//!
//! [`Layout::of`] works out where everything stands, which is the mock's
//! `boot-menu-mock.html` times the [`Scale`] of the screen's width: the
//! column centered, the header with the mark, the entries 46 high and 4
//! apart, the hint, the start-trouble screens' title and paragraphs, the
//! edit screen's field. [`Layout::paint`] draws it. A redraw is the whole
//! picture again; [`changed`] says which rows differ from the last one, so
//! that the program sends only those. Only the chosen entry has a box.
//!
//! When the screen differs from the mock, compare the boxes of the layout
//! (`tests.rs` names the mock's numbers each is checked against) and then
//! the letters: a face the look asks for and the sheet lacks is drawn as no
//! words at all, so check [`FACES`] against what `ob` drew.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Range;

use radix_look::color::{
    self, CAP_BORDER_ALPHA, CHOSEN_BORDER, CHOSEN_BORDER_ALPHA, CHOSEN_FILL, CHOSEN_FILL_ALPHA,
    FIELD_FILL_ALPHA, FIXED_BORDER_ALPHA, HINT, NAVY, QUIET, TEXT, WHITE,
};
use radix_look::{Glow, Scale, Startup, mark};

use crate::menu::{Menu, Part, Screen};
use crate::plan::Launch;
use crate::sheet::{Face, Sheet, Weight};
use crate::text::Scene;
use crate::words::{self, Fixed, Form, Hint};
use letters::{fit, wrap};
use shapes::{Border, Canvas, Outline, SUB};

mod letters;
mod shapes;

#[cfg(test)]
mod tests;

/// A face the look sets words in: its size at scale 1, its weight, and
/// what it draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Role {
    /// The size in pixels at scale 1.
    pub size: usize,
    /// The weight.
    pub weight: Weight,
    /// What words it draws, which says what characters `ob` draws for it.
    pub draws: Draws,
}

/// What words a [`Role`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draws {
    /// Words from outside the program too: an entry's title, a command
    /// line, why a start failed. Its faces hold every character the menu
    /// can show.
    Anything,
    /// [`NAME`] alone.
    Name,
    /// [`LIST_MARK`] alone.
    ListMark,
    /// The crumbs ([`Crumb`]).
    Crumbs,
}

impl Draws {
    /// The only sentences drawn, or none for [`Draws::Anything`].
    #[must_use]
    pub fn only(self) -> Option<Vec<String>> {
        match self {
            Draws::Anything => None,
            Draws::Name => Some(alloc::vec![String::from(NAME)]),
            Draws::ListMark => Some(alloc::vec![String::from(LIST_MARK)]),
            Draws::Crumbs => Some(Crumb::ALL.iter().map(|crumb| crumb.words()).collect()),
        }
    }
}

/// The name in the header.
pub const NAME: &str = "Dukovo";
/// The mark that says an entry opens a list, and that comes before a crumb.
pub const LIST_MARK: &str = "\u{203a}";

/// What the header says after [`NAME`]: where in the menu the screen is.
/// A crumb added here goes in [`Crumb::ALL`] too, or its face lacks its
/// letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crumb {
    /// The list of other ways to start.
    Troubleshooting,
    /// The install stick's menu.
    InstallStick,
    /// The edit screen.
    StartOptions,
}

impl Crumb {
    /// Every crumb, for the letters of its face.
    pub const ALL: [Crumb; 3] = [Crumb::Troubleshooting, Crumb::InstallStick, Crumb::StartOptions];

    /// What is drawn: the list's mark and the words.
    #[must_use]
    pub fn words(self) -> String {
        let words = match self {
            Crumb::Troubleshooting => Fixed::Troubleshooting,
            Crumb::InstallStick => Fixed::InstallStick,
            Crumb::StartOptions => Fixed::StartOptions,
        };
        alloc::format!("{LIST_MARK} {}", words.text())
    }
}

/// [`NAME`] beside the mark.
const BRAND: Role = Role { size: 32, weight: Weight::Bold, draws: Draws::Name };
/// The titles of the screens about a start.
const TITLE: Role = Role { size: 30, weight: Weight::Bold, draws: Draws::Anything };
/// [`LIST_MARK`] at the end of an entry that opens a list.
const OPENS: Role = Role { size: 30, weight: Weight::Regular, draws: Draws::ListMark };
/// The crumb after [`NAME`].
const CRUMB: Role = Role { size: 26, weight: Weight::Regular, draws: Draws::Crumbs };
/// The entries.
const ENTRY: Role = Role { size: 24, weight: Weight::Regular, draws: Draws::Anything };
/// The paragraphs and the edit line.
const PARAGRAPH: Role = Role { size: 22, weight: Weight::Regular, draws: Draws::Anything };
/// The notes.
const NOTE: Role = Role { size: 20, weight: Weight::Regular, draws: Draws::Anything };
/// The hints, and the letters of a key's cap.
const SMALL: Role = Role { size: 18, weight: Weight::Regular, draws: Draws::Anything };

/// Every face the look uses, which `ob` draws at each [`Scale`] ([`wanted`]).
pub const FACES: [Role; 8] = [BRAND, TITLE, OPENS, CRUMB, ENTRY, PARAGRAPH, NOTE, SMALL];

/// A face `ob` draws for the look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The size in pixels.
    pub size: u16,
    /// The weight.
    pub weight: Weight,
    /// The characters, when every role set in it draws only the program's
    /// own few words: theirs, and the cut's and the stand-in's for a
    /// character a face lacks. None for a face that holds every character
    /// the menu can show.
    pub only: Option<Vec<char>>,
}

/// Every face the look sets words in, at every [`Scale`], by size and
/// weight. A face of a size two roles share holds what both draw.
#[must_use]
pub fn wanted() -> Vec<Wanted> {
    let mut faces: BTreeMap<(u16, Weight), Option<BTreeSet<char>>> = BTreeMap::new();
    for scale in Scale::ALL {
        for role in FACES {
            let size = u16::try_from(scale.px(role.size)).unwrap_or(u16::MAX);
            let held = faces.entry((size, role.weight)).or_insert_with(|| Some(BTreeSet::new()));
            match (held.as_mut(), role.draws.only()) {
                (Some(characters), Some(sentences)) => {
                    characters.extend(sentences.iter().flat_map(|sentence| sentence.chars()));
                    characters.extend(letters::ALWAYS);
                }
                _ => *held = None,
            }
        }
    }
    faces
        .into_iter()
        .map(|((size, weight), only)| Wanted {
            size,
            weight,
            only: only.map(|characters| characters.into_iter().collect()),
        })
        .collect()
}

/// The note's fill, white at 7%, which the mock's `.note` gives.
const NOTE_FILL_ALPHA: u8 = 18;
/// The note's border at 25%, which the mock's `.note` gives.
const NOTE_BORDER_ALPHA: u8 = 64;

/// What the screen is drawn on before anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    /// Plain navy.
    Navy,
    /// The navy glow, on the screens about a start.
    Glow,
}

/// A key's cap, or the mark of a list, at the end of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trailing {
    Nothing,
    Opens,
    Key(char),
}

/// The edit screen's line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Field {
    before: String,
    flags: String,
    after: String,
    caret: (Part, usize),
}

/// What an item of the layout shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    /// The mark alone.
    Mark,
    /// The mark, [`NAME`] and a crumb.
    Brand(Option<Crumb>),
    Title(String),
    Paragraph {
        lines: Vec<String>,
        color: color::Rgb,
    },
    Entry {
        title: String,
        chosen: bool,
        trailing: Trailing,
    },
    Hint(String),
    Note(Vec<String>),
    Field(Field),
}

/// A thing on the screen: where it starts down the screen and how high it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    y: i32,
    height: i32,
    content: Content,
}

/// The screen's lengths at its [`Scale`], and its faces.
struct Measure<'s, 'a> {
    sheet: &'s Sheet<'a>,
    scale: Scale,
}

impl<'a> Measure<'_, 'a> {
    /// `pixels` at scale 1, as pixels at this scale.
    fn px(&self, pixels: usize) -> i32 {
        i32::try_from(self.scale.px(pixels)).unwrap_or(i32::MAX)
    }

    fn face(&self, role: Role) -> Option<&Face<'a>> {
        self.sheet.face(self.scale.px(role.size), role.weight)
    }

    /// The distance between the lines of `role`: the mock's 1.2 times
    /// its size if the sheet lacks it.
    fn line(&self, role: Role) -> i32 {
        self.face(role)
            .map_or_else(|| self.px(role.size * 6 / 5), |face| i32::from(face.line_height))
    }

    /// A border's width in sixteenths of a pixel: 1.5 at scale 1.
    fn border(&self) -> i32 {
        12 * i32::from(self.scale.halves())
    }

    /// A border's width in whole pixels, for what it adds to a height.
    fn border_pixels(&self) -> i32 {
        (self.border() + SUB / 2) / SUB
    }

    /// The row of the baseline of `role`'s letters on a line that starts at
    /// `top` and is `room` high, with the letters in the middle.
    fn baseline(&self, role: Role, top: i32, room: i32) -> i32 {
        self.face(role).map_or(top, |face| {
            let (ascent, descent) = (i32::from(face.ascent), i32::from(face.descent));
            top + (room - ascent - descent + 1).div_euclid(2) + ascent
        })
    }

    /// The width of `words` in `role`, in 64ths of a pixel.
    fn width(&self, role: Role, words: &str) -> i32 {
        self.face(role).map_or(0, |face| letters::width(face, words))
    }

    /// `words` cut to `room` pixels, with `…` where they were.
    fn fitted(&self, role: Role, words: &str, room: i32) -> String {
        self.face(role).map_or_else(String::new, |face| fit(face, words, room * 64).into_owned())
    }

    /// `words` in lines of at most `room` pixels.
    fn wrapped(&self, role: Role, words: &str, room: i32) -> Vec<String> {
        self.face(role).map_or_else(Vec::new, |face| wrap(face, words, room * 64))
    }

    /// The capital that stands in a key's cap.
    fn cap_width(&self, key: char) -> i32 {
        self.width(SMALL, &key.to_ascii_uppercase().to_string())
    }
}

/// The items of a screen as they are added, from the top.
struct Builder<'s, 'a> {
    measure: Measure<'s, 'a>,
    /// The column's width in pixels.
    column: i32,
    height: i32,
    items: Vec<Item>,
    /// Where the last item ends and the margin below it.
    end: i32,
    below: i32,
}

impl Builder<'_, '_> {
    /// The room between items, which the mock's column keeps.
    fn gap(&self) -> i32 {
        self.measure.px(4)
    }

    /// Adds an item with the margins above and below it that the mock's
    /// CSS gives it, which do not collapse into the gap.
    fn add(&mut self, content: Content, height: i32, (above, below): (i32, i32)) {
        let y =
            if self.items.is_empty() { above } else { self.end + self.below + self.gap() + above };
        self.items.push(Item { y, height, content });
        self.end = y + height;
        self.below = below;
    }

    fn brand(&mut self, crumb: Option<Crumb>) {
        let height = self.measure.px(44);
        let below = self.measure.px(22);
        self.add(Content::Brand(crumb), height, (0, below));
    }

    fn mark(&mut self) {
        let height = self.measure.px(44);
        self.add(Content::Mark, height, (0, 0));
    }

    fn title(&mut self, words: &str) {
        let m = &self.measure;
        let shown = m.fitted(TITLE, words, self.column);
        let margins = (m.px(20), m.px(8));
        let height = m.line(TITLE);
        self.add(Content::Title(shown), height, margins);
    }

    fn paragraph(&mut self, words: &str, color: color::Rgb) {
        let m = &self.measure;
        let lines = m.wrapped(PARAGRAPH, words, self.column);
        let (height, below) = (lines.len() as i32 * m.line(PARAGRAPH), m.px(14));
        self.add(Content::Paragraph { lines, color }, height, (0, below));
    }

    /// A box of words below what is there, `above` apart.
    fn note(&mut self, words: &str, above: i32) {
        let (content, height) = note_box(&self.measure, self.column, words);
        self.add(content, height, (above, 0));
    }

    fn rows(&mut self, menu: &Menu<'_>) {
        let (row, gap) = (self.measure.px(46), self.gap());
        // What the hint line below needs; rows past what is left are not
        // shown, and the chosen one always is.
        let below = self.measure.px(26) + gap + self.measure.line(SMALL);
        let used = if self.items.is_empty() { 0 } else { self.end + self.below + gap };
        let fits = ((self.height - used - below + gap) / (row + gap)).max(1);
        let fits = usize::try_from(fits).unwrap_or(1);
        let selected = menu.selected();
        let first = if menu.rows().len() > fits { (selected + 1).saturating_sub(fits) } else { 0 };
        for (index, entry) in menu.rows().iter().enumerate().skip(first).take(fits) {
            let trailing = match entry.hotkey {
                _ if entry.opens_list => Trailing::Opens,
                Some(key) => Trailing::Key(key),
                None => Trailing::Nothing,
            };
            let title = self.entry_title(&entry.title, trailing);
            self.add(Content::Entry { title, chosen: index == selected, trailing }, row, (0, 0));
        }
    }

    /// An entry's words cut to the room its text has: the column less the
    /// border and padding on each side and what stands at its end.
    fn entry_title(&self, title: &str, trailing: Trailing) -> String {
        let m = &self.measure;
        let sides = 2 * (m.border() * 4 + m.px(16) * 64);
        let beside = match trailing {
            Trailing::Nothing => 0,
            Trailing::Opens => m.width(OPENS, LIST_MARK) + m.px(16) * 64,
            Trailing::Key(key) => cap_size(m, key).0 * 4 + m.px(16) * 64,
        };
        m.fitted(ENTRY, title, (self.column * 64 - sides - beside) / 64)
    }

    /// The hint with its countdown, or the note that stands in its place.
    fn hint(&mut self, menu: &Menu<'_>) {
        if let Some(note) = menu.note() {
            let above = self.measure.px(22);
            self.note(note.text(), above);
            return;
        }
        let Some(hint) = menu.hint() else { return };
        let normally = menu.starts_normally();
        let said = words::with_countdown(
            hint.text(Form::Screen),
            menu.seconds_left(),
            normally,
            Form::Screen,
        );
        let m = &self.measure;
        let shown = m.fitted(SMALL, &said, self.column);
        let (above, height) = (m.px(26), m.line(SMALL));
        self.add(Content::Hint(shown), height, (above, 0));
    }

    fn field(&mut self, menu: &Menu<'_>) {
        let Some(line) = menu.edit_line() else { return };
        let field = Field {
            before: line.before(),
            flags: if line.flags().is_empty() {
                String::from(Fixed::NoReleaseFlags.text())
            } else {
                String::from(line.flags())
            },
            after: line.after(),
            caret: line.cursor(),
        };
        let height = self.measure.px(52);
        self.add(Content::Field(field), height, (0, 0));
    }
}

/// A note's lines and its height: the lines, 10 above and below them and
/// the border.
fn note_box(m: &Measure<'_, '_>, column: i32, words: &str) -> (Content, i32) {
    let room = column - 2 * (m.border_pixels() + m.px(16));
    let lines = m.wrapped(NOTE, words, room);
    let height = lines.len() as i32 * m.line(NOTE) + 2 * (m.px(10) + m.border_pixels());
    (Content::Note(lines), height)
}

/// A key's cap: its width in sixteenths of a pixel, and its height.
fn cap_size(m: &Measure<'_, '_>, key: char) -> (i32, i32) {
    let across = m.cap_width(key) * SUB / 64 + 2 * SUB * m.px(9) + 2 * m.border();
    (across, SUB * m.px(28) + 2 * m.border())
}

/// The screen as items placed on it, from a [`Scene`]; what the program
/// keeps to add a note and to draw again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    width: usize,
    height: usize,
    scale: Scale,
    ground: Ground,
    /// The column's left edge and its width.
    left: i32,
    column: i32,
    items: Vec<Item>,
    /// Where the last item ends.
    bottom: i32,
}

impl Layout {
    /// The screen `width` by `height` pixels shows for `scene`, or nothing
    /// for a menu that is hidden.
    #[must_use]
    pub fn of(sheet: &Sheet<'_>, scene: &Scene<'_>, width: usize, height: usize) -> Option<Layout> {
        let menu = scene.menu;
        let (columns, ground) = match menu.screen() {
            Screen::Hidden => return None,
            Screen::StartTrouble | Screen::CouldNotStart => (900, Ground::Glow),
            Screen::Edit => (1100, Ground::Navy),
            Screen::Menu | Screen::Troubleshooting => (760, Ground::Navy),
        };
        let scale = Scale::for_width(width);
        let measure = Measure { sheet, scale };
        let column = measure.px(columns);
        let mut builder = Builder {
            measure,
            column,
            height: i32::try_from(height).unwrap_or(i32::MAX),
            items: Vec::new(),
            end: 0,
            below: 0,
        };
        screen(&mut builder, scene);
        let total = builder.end + builder.below;
        let top = (builder.height - total).max(0) / 2;
        let mut items = builder.items;
        for item in &mut items {
            item.y += top;
        }
        let left = (i32::try_from(width).unwrap_or(i32::MAX) - column).max(0) / 2;
        Some(Layout {
            width,
            height,
            scale,
            ground,
            left,
            column,
            items,
            bottom: top + builder.end,
        })
    }

    /// Adds a note below everything else, 22 pixels from it, which does not
    /// move what is there.
    pub fn note(&mut self, sheet: &Sheet<'_>, words: &str) {
        let measure = Measure { sheet, scale: self.scale };
        let (content, height) = note_box(&measure, self.column, words);
        let y = self.bottom + measure.px(22);
        self.items.push(Item { y, height, content });
        self.bottom = y + height;
    }

    /// Draws the screen into `pixels`, `width` pixels to a row.
    pub fn paint(&self, sheet: &Sheet<'_>, pixels: &mut [u32]) {
        let mut canvas = Canvas::new(pixels, self.width);
        match self.ground {
            Ground::Navy => canvas.fill(NAVY),
            Ground::Glow => {
                let glow = Glow::new(self.width, self.height);
                for y in 0..self.height {
                    let row = glow.row(y);
                    canvas.set_row(y, |x| row.pixel(x));
                }
            }
        }
        let measure = Measure { sheet, scale: self.scale };
        for item in &self.items {
            self.paint_item(&mut canvas, &measure, item);
        }
    }

    fn paint_item(&self, canvas: &mut Canvas<'_>, m: &Measure<'_, '_>, item: &Item) {
        let (x, y) = (self.left, item.y);
        let everywhere = 0..i32::try_from(self.width).unwrap_or(i32::MAX);
        let say = |canvas: &mut Canvas<'_>, role, at: (i32, i32), words: &str, color| {
            if let Some(face) = m.face(role) {
                letters::draw(canvas, face, at, words, color, &everywhere);
            }
        };
        match &item.content {
            Content::Mark => {
                paint_mark(canvas, m, x, y);
            }
            Content::Brand(crumb) => {
                let mark = paint_mark(canvas, m, x, y);
                let name_at = (x + mark + m.px(14)) * 64;
                let baseline = m.baseline(BRAND, y, item.height);
                say(canvas, BRAND, (name_at, baseline), NAME, TEXT);
                if let Some(crumb) = crumb {
                    let at = name_at + m.width(BRAND, NAME) + m.px(14) * 64;
                    let baseline = m.baseline(CRUMB, y, item.height);
                    say(canvas, CRUMB, (at, baseline), &crumb.words(), QUIET);
                }
            }
            Content::Title(words) => {
                say(canvas, TITLE, (x * 64, m.baseline(TITLE, y, item.height)), words, TEXT);
            }
            Content::Paragraph { lines, color } => {
                for (number, words) in lines.iter().enumerate() {
                    let top = y + number as i32 * m.line(PARAGRAPH);
                    let at = (x * 64, m.baseline(PARAGRAPH, top, m.line(PARAGRAPH)));
                    say(canvas, PARAGRAPH, at, words, *color);
                }
            }
            Content::Entry { title, chosen, trailing } => {
                self.paint_entry(canvas, m, item, (title, *chosen, *trailing));
            }
            Content::Hint(words) => {
                say(canvas, SMALL, (x * 64, m.baseline(SMALL, y, item.height)), words, HINT);
            }
            Content::Note(lines) => {
                let outline = Outline::of_pixels(x, y, self.column, item.height, m.px(6));
                let border = Border {
                    color: CHOSEN_BORDER,
                    alpha: NOTE_BORDER_ALPHA,
                    width: m.border(),
                    dashed: false,
                };
                canvas.boxed(outline, Some((WHITE, NOTE_FILL_ALPHA)), Some(border));
                let at = (x + m.px(16)) * 64 + m.border() * 4;
                let top = y + m.border_pixels() + m.px(10);
                for (number, words) in lines.iter().enumerate() {
                    let line = top + number as i32 * m.line(NOTE);
                    say(canvas, NOTE, (at, m.baseline(NOTE, line, m.line(NOTE))), words, TEXT);
                }
            }
            Content::Field(field) => self.paint_field(canvas, m, item, field),
        }
    }

    fn paint_entry(
        &self,
        canvas: &mut Canvas<'_>,
        m: &Measure<'_, '_>,
        item: &Item,
        (title, chosen, trailing): (&str, bool, Trailing),
    ) {
        let (x, y) = (self.left, item.y);
        let everywhere = 0..i32::try_from(self.width).unwrap_or(i32::MAX);
        if chosen {
            let outline = Outline::of_pixels(x, y, self.column, item.height, m.px(6));
            let border = Border {
                color: CHOSEN_BORDER,
                alpha: CHOSEN_BORDER_ALPHA,
                width: m.border(),
                dashed: false,
            };
            canvas.boxed(outline, Some((CHOSEN_FILL, CHOSEN_FILL_ALPHA)), Some(border));
        }
        let words = if chosen { WHITE } else { TEXT };
        if let Some(face) = m.face(ENTRY) {
            let at = ((x + m.px(16)) * 64 + m.border() * 4, m.baseline(ENTRY, y, item.height));
            letters::draw(canvas, face, at, title, words, &everywhere);
        }
        // The content's right edge, in sixteenths of a pixel.
        let right = (x + self.column - m.px(16)) * SUB - m.border();
        match trailing {
            Trailing::Nothing => {}
            Trailing::Opens => {
                if let Some(face) = m.face(OPENS) {
                    let width = letters::width(face, LIST_MARK);
                    let at = (right * 4 - width, m.baseline(OPENS, y, item.height));
                    letters::draw(canvas, face, at, LIST_MARK, QUIET, &everywhere);
                }
            }
            Trailing::Key(key) => {
                let (across, high) = cap_size(m, key);
                let top = y * SUB + (item.height * SUB - high) / 2;
                let outline = Outline::new(right - across, top, right, top + high, m.px(5) * SUB);
                let border = Border {
                    color: CHOSEN_BORDER,
                    alpha: CAP_BORDER_ALPHA,
                    width: m.border(),
                    dashed: false,
                };
                canvas.boxed(outline, None, Some(border));
                if let Some(face) = m.face(SMALL) {
                    let line = (top + m.border() + SUB / 2).div_euclid(SUB);
                    let baseline = m.baseline(SMALL, line, m.px(28));
                    let at = ((right - across + m.border() + SUB * m.px(9)) * 4, baseline);
                    let letter = key.to_ascii_uppercase().to_string();
                    letters::draw(canvas, face, at, &letter, QUIET, &everywhere);
                }
            }
        }
    }

    fn paint_field(
        &self,
        canvas: &mut Canvas<'_>,
        m: &Measure<'_, '_>,
        item: &Item,
        field: &Field,
    ) {
        let (x, y) = (self.left, item.y);
        let outline = Outline::of_pixels(x, y, self.column, item.height, m.px(6));
        let border = Border {
            color: CHOSEN_BORDER,
            alpha: CHOSEN_BORDER_ALPHA,
            width: m.border(),
            dashed: false,
        };
        canvas.boxed(outline, Some((WHITE, FIELD_FILL_ALPHA)), Some(border));
        let Some(face) = m.face(PARAGRAPH) else { return };
        let (start, end) = (
            (x + m.px(14)) * 64 + m.border() * 4,
            (x + self.column - m.px(14)) * 64 - m.border() * 4,
        );
        let gap = m.px(10) * 64;
        let flags = letters::width(face, &field.flags);
        let (padding, bw) = (m.px(8) * 64, m.border() * 4);
        let before = letters::width(face, &field.before);
        let flags_at = start + before + gap;
        let after_at = flags_at + flags + 2 * (padding + bw) + gap;
        let (part, offset) = field.caret;
        let (text, origin) = match part {
            Part::Before => (&field.before, start),
            Part::After => (&field.after, after_at),
        };
        let caret = origin + prefix_width(face, text, offset);
        // A line longer than the field scrolls so that the caret shows.
        let caret_width = m.px(2).max(1);
        let scrolled = (caret + caret_width * 64 - end).max(0);
        let columns = (start / 64)..(end / 64);
        let baseline = m.baseline(PARAGRAPH, y, item.height);
        letters::draw(canvas, face, (start - scrolled, baseline), &field.before, TEXT, &columns);
        letters::draw(canvas, face, (after_at - scrolled, baseline), &field.after, TEXT, &columns);
        let box_left = (flags_at - scrolled) / 64;
        if box_left >= columns.start
            && (flags_at - scrolled + flags + 2 * (padding + bw)) / 64 <= columns.end
        {
            self.paint_flags(canvas, m, (box_left, y, item.height), (face, &field.flags, flags));
        }
        let column = ((caret - scrolled + 32) >> 6, y + (item.height - m.px(28)) / 2);
        canvas.rectangle(column.0, column.1, caret_width, m.px(28), TEXT);
    }

    /// The image's flags in a dashed box, at the column `left` of a field
    /// that starts at `y` and is `room` high.
    fn paint_flags(
        &self,
        canvas: &mut Canvas<'_>,
        m: &Measure<'_, '_>,
        (left, y, room): (i32, i32, i32),
        (face, flags, width): (&Face<'_>, &str, i32),
    ) {
        let (padding, bw) = (m.px(8), m.border());
        let across = (width * SUB / 64) + 2 * (padding * SUB + bw);
        let high = SUB * m.line(PARAGRAPH) + 2 * bw;
        let top = y * SUB + (room * SUB - high) / 2;
        let outline = Outline::new(left * SUB, top, left * SUB + across, top + high, m.px(4) * SUB);
        let border =
            Border { color: CHOSEN_BORDER, alpha: FIXED_BORDER_ALPHA, width: bw, dashed: true };
        canvas.boxed(outline, None, Some(border));
        let line = (top + bw + SUB / 2).div_euclid(SUB);
        let baseline = m.baseline(PARAGRAPH, line, m.line(PARAGRAPH));
        let at = ((left * SUB + bw + padding * SUB) * 4, baseline);
        let everywhere = 0..i32::try_from(self.width).unwrap_or(i32::MAX);
        letters::draw(canvas, face, at, flags, HINT, &everywhere);
    }
}

/// The width of the first `count` characters of `words`.
fn prefix_width(face: &Face<'_>, words: &str, count: usize) -> i32 {
    let end = words.char_indices().nth(count).map_or(words.len(), |(at, _)| at);
    letters::width(face, &words[..end])
}

/// Draws the mark of the header or of a title at `x`, `y`; gives its width,
/// which is 33 at scale 1 when the sheet has no mark that high.
fn paint_mark(canvas: &mut Canvas<'_>, m: &Measure<'_, '_>, x: i32, y: i32) -> i32 {
    let Some(mark) = mark(m.scale.px(44)) else { return m.px(33) };
    let everywhere = 0..i32::try_from(canvas.width()).unwrap_or(i32::MAX);
    canvas.mask(&mark, x, y, WHITE, &everywhere);
    i32::try_from(mark.width()).unwrap_or(0)
}

/// Fills `builder` with what `scene` shows, from the top.
fn screen(builder: &mut Builder<'_, '_>, scene: &Scene<'_>) {
    let menu = scene.menu;
    match menu.screen() {
        Screen::Hidden => {}
        Screen::Menu | Screen::Troubleshooting => {
            let crumb = match (menu.screen(), menu.hint()) {
                (Screen::Troubleshooting, _) => Some(Crumb::Troubleshooting),
                (_, Some(Hint::Stick)) => Some(Crumb::InstallStick),
                _ => None,
            };
            builder.brand(crumb);
            if menu.screen() == Screen::Menu {
                for notice in scene.notices {
                    builder.paragraph(notice, QUIET);
                }
            }
            builder.rows(menu);
            builder.hint(menu);
        }
        Screen::StartTrouble => {
            builder.mark();
            builder.title(&words::did_not_finish(scene.starts));
            builder.paragraph(menu.trouble_line().text(), QUIET);
            builder.rows(menu);
            builder.hint(menu);
        }
        Screen::CouldNotStart => {
            builder.mark();
            if let Some(stopped) = scene.stopped {
                let seconds = menu.seconds_left().unwrap_or(0);
                builder.title(&words::could_not_start(stopped.title));
                builder.paragraph(stopped.reason, QUIET);
                let next = words::next_starts_in(stopped.next, stopped.previous, seconds);
                builder.paragraph(&next, TEXT);
            }
            builder.rows(menu);
        }
        Screen::Edit => {
            builder.brand(Some(Crumb::StartOptions));
            let title = menu.rows().get(menu.selected()).map_or("", |row| row.title.as_str());
            builder.paragraph(&words::edit_subtitle(title), QUIET);
            builder.field(menu);
            builder.hint(menu);
        }
    }
}

/// The rows that differ between two pictures `width` pixels wide, from the
/// first to after the last, or none if they are the same. Pictures of
/// different sizes differ everywhere.
#[must_use]
pub fn changed(before: &[u32], after: &[u32], width: usize) -> Option<Range<usize>> {
    let width = width.max(1);
    if before.len() != after.len() {
        return Some(0..after.len().div_ceil(width));
    }
    let mut rows = before.chunks(width).zip(after.chunks(width)).enumerate();
    let first = rows.by_ref().find(|(_, (old, new))| old != new)?.0;
    let last = rows.rfind(|(_, (old, new))| old != new).map_or(first, |(row, _)| row);
    Some(first..last + 1)
}

/// What the screen shows as a system starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    /// The kernel's startup screen at its start, so that the menu gives
    /// way to the screen the kernel then keeps with no blink.
    Startup,
    /// Black, as a system that draws its own screen from nothing finds it.
    Black,
}

/// What `launch` leaves the screen as: the startup screen for a Dukovo
/// system whose command line is quiet, black for anything else (Windows,
/// the firmware's settings, the memory test, a start that shows the
/// kernel's messages).
#[must_use]
pub fn leaving(launch: &Launch) -> Leaving {
    match launch {
        Launch::Image { request, .. }
            if request
                .before
                .split_whitespace()
                .chain(request.after.split_whitespace())
                .any(|word| word == "quiet") =>
        {
            Leaving::Startup
        }
        _ => Leaving::Black,
    }
}

/// Draws what the screen is left as for `leaving`, `width` pixels to a row.
pub fn leave(leaving: Leaving, width: usize, pixels: &mut [u32]) {
    let mut canvas = Canvas::new(pixels, width);
    match leaving {
        Leaving::Black => canvas.fill([0, 0, 0]),
        Leaving::Startup => {
            let height = canvas.height();
            let startup = Startup::new(width, height);
            let mut row = alloc::vec![NAVY; width];
            for y in 0..height {
                startup.row(y, 0..width, 0, |x, color| row[x] = color);
                canvas.set_row(y, |x| row[x]);
            }
        }
    }
}

/// The line of the log that names the screen's mode `number`, `width` by
/// `height` pixels, and says whether the menu is `shown` in it.
#[must_use]
pub fn mode_line((number, width, height): (u32, usize, usize), shown: bool) -> String {
    let shown = if shown { ", shown" } else { "" };
    format!("boot-manager: screen mode {number}: {width}x{height}{shown}")
}

/// The mode to switch the screen to, if any: none while `current` (its
/// width and height) is at least 800 by 600, otherwise the largest of
/// `modes` (each its number, width and height) up to 1920 by 1200, if that is
/// larger than `current`.
#[must_use]
pub fn mode_for(current: (usize, usize), modes: &[(u32, usize, usize)]) -> Option<u32> {
    if current.0 >= 800 && current.1 >= 600 {
        return None;
    }
    let best =
        modes.iter().filter(|&&(_, width, height)| width <= 1920 && height <= 1200).max_by_key(
            |&&(number, width, height)| (width * height, width, core::cmp::Reverse(number)),
        )?;
    (best.1 * best.2 > current.0 * current.1).then_some(best.0)
}
