// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A card's [parts](Part), one below the other: what is to be drawn for
//! each, where, and what of it can be pressed. Places are from the top
//! left corner of the column the parts stand in, however far the card is
//! scrolled.

use super::flow::{self, Piece};
use super::{Icon, Kind, Part, Place, Row, Span, Spot, Tile, WHOLE};
use crate::canvas::{Canvas, Colour, PIXEL, Rect};
use crate::letters::{Face, Letters, fitted};
use crate::theme::Theme;

/// The weight of a name and of an address's host.
const BOLD: u16 = 700;

/// The word before a card's details.
pub const DETAILS: &str = "Details";

/// The sizes a card is set in, which all follow the size of the body's
/// letters: 1 em.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Set<'a> {
    pub theme: &'a Theme,
    pub letters: &'a dyn Letters,
}

impl Set<'_> {
    /// `hundredths` of an em, in pixels.
    pub fn em(&self, hundredths: i32) -> i32 {
        (self.theme.text.body * hundredths + 500) / 1000
    }

    /// How wide a line of a frame is: `ordinary` hairlines, or two in
    /// high contrast.
    pub fn frame(&self, ordinary: i32) -> i32 {
        let wide = if self.theme.consent.contrast { 2 } else { ordinary };
        wide * self.theme.hairline
    }

    /// Letters `percent` of the body's, of `weight`.
    pub fn face(&self, percent: i32, weight: u16) -> Face {
        Face::of(self.theme.text.body * percent / 100, weight)
    }

    /// The body's letters.
    pub fn body(&self) -> Face {
        self.theme.text.body_face()
    }

    /// The smaller letters.
    pub fn small(&self) -> Face {
        self.face(92, Face::PLAIN)
    }
}

/// Something to draw.
#[derive(Clone, Debug)]
pub(super) enum Item {
    /// A box with round corners, a line `width` wide around it, and a
    /// fill from the first color at its top to the second at its
    /// bottom.
    Box { rect: Rect, radius: i32, width: i32, line: Colour, fill: [Colour; 2] },
    /// A plain rectangle.
    Bar { rect: Rect, color: Colour },
    /// Words.
    Text { at: (i32, i32), text: String, face: Face, color: Colour },
    /// An icon of the card's own.
    Icon { rect: Rect, icon: Icon<'static> },
    /// An app's own icon.
    Picture { rect: Rect, size: i32, pixels: Vec<u8> },
    /// A picture that the card is about, at the size it shows in.
    Shown { rect: Rect, pixels: Vec<u8> },
    /// A round button of a list, filled if it is the one picked.
    Radio { rect: Rect, on: bool, line: Colour },
    /// A tick in its box.
    Tick { rect: Rect },
    /// The triangle before the details, pointing down when they are
    /// open.
    Triangle { rect: Rect, open: bool },
    /// One thing while the pointer is on `spot`, and another, or nothing,
    /// while it is not.
    Lit { spot: Spot, on: Box<Item>, off: Option<Box<Item>> },
}

impl Item {
    /// The icon `icon` in `rect`.
    fn icon(rect: Rect, icon: Icon<'_>) -> Item {
        let icon = match icon {
            Icon::App { size, pixels } => {
                return Item::Picture { rect, size, pixels: pixels.to_vec() };
            }
            Icon::Client => Icon::Client,
            Icon::Note => Icon::Note,
            Icon::Warning => Icon::Warning,
            Icon::Blocked => Icon::Blocked,
            Icon::Lock => Icon::Lock,
            Icon::Address => Icon::Address,
            Icon::Person => Icon::Person,
            Icon::Key => Icon::Key,
        };
        Item::Icon { rect, icon }
    }
}

/// The column of a card's parts.
pub(super) struct Column<'s> {
    set: Set<'s>,
    width: i32,
    /// Where the next thing goes.
    y: i32,
    pub items: Vec<Item>,
    pub spots: Vec<(Spot, Rect)>,
    /// The place of each tile's picture, and where the tiles begin.
    pub pictures: Vec<Rect>,
    pub tiles_from: Option<i32>,
    /// The rectangle of each part.
    pub parts: Vec<Rect>,
}

/// Each span of `words` as a piece in `face`'s size and, where it is the
/// card's own words, `color`.
fn pieces<'a>(set: Set<'_>, words: &[Span<'a>], face: Face, color: Colour) -> Vec<Piece<'a>> {
    let text = set.theme.consent.text;
    let code = set.theme.text.key_face().weight;
    words
        .iter()
        .map(|span| {
            let (face, color) = match span.kind {
                Kind::Words => (face, color),
                Kind::Name => (Face::of(face.size, BOLD), text),
                Kind::Code => (Face::of(face.size, code), text),
            };
            Piece { text: span.text, face, color, underline: false }
        })
        .collect()
}

/// A piece of plain words.
pub(super) fn plain(text: &str, face: Face, color: Colour) -> Piece<'_> {
    Piece { text, face, color, underline: false }
}

/// The size that a picture of `size` shows in where there is `room`: its own,
/// or as much less as both its sides need.
fn within(size: (i32, i32), room: (i32, i32)) -> (i32, i32) {
    let (wide, high) = (i64::from(size.0.max(1)), i64::from(size.1.max(1)));
    let (most_wide, most_high) = (i64::from(room.0.max(1)), i64::from(room.1.max(1)));
    // Both are no more than the room, which is an i32.
    let side = |side: i64| side.max(1) as i32;
    if wide <= most_wide && high <= most_high {
        (side(wide), side(high))
    } else if wide * most_high > high * most_wide {
        (side(most_wide), side(high * most_wide / wide))
    } else {
        (side(wide * most_high / high), side(most_high))
    }
}

/// The picture `pixels`, `from` large, made `to`, which is no larger: each
/// pixel is the average of those it stands for, so that thin letters stay to
/// be seen. None if it has not as many pixels as its size.
fn made(pixels: &[u8], from: (i32, i32), to: (i32, i32)) -> Option<Vec<u8>> {
    let whole = Rect::new(0, 0, from.0, from.1);
    if whole.is_empty() || pixels.len() != Canvas::bytes_of(&whole) {
        return None;
    }
    let pixels = pixels.as_chunks::<PIXEL>().0;
    let share =
        |at: i32, from: i32, to: i32| (i64::from(at) * i64::from(from) / i64::from(to)) as i32;
    let mut made = Vec::with_capacity(Canvas::bytes_of(&Rect::new(0, 0, to.0, to.1)));
    for y in 0..to.1 {
        let (top, bottom) = (share(y, from.1, to.1), share(y + 1, from.1, to.1));
        for x in 0..to.0 {
            let (left, right) = (share(x, from.0, to.0), share(x + 1, from.0, to.0));
            let (mut sums, mut count) = ([0u64; PIXEL], 0);
            for row in top..bottom.max(top + 1) {
                let start = (row * from.0) as usize;
                let span = start + left as usize..start + right.max(left + 1) as usize;
                for pixel in &pixels[span] {
                    sums.iter_mut().zip(pixel).for_each(|(sum, part)| *sum += u64::from(*part));
                    count += 1;
                }
            }
            made.extend(sums.map(|sum| (sum / count) as u8));
        }
    }
    Some(made)
}

impl<'s> Column<'s> {
    /// The parts `parts` in a column `width` wide.
    pub fn of(set: Set<'s>, width: i32, parts: &[Part<'_>]) -> Column<'s> {
        let mut column = Column {
            set,
            width,
            y: 0,
            items: Vec::new(),
            spots: Vec::new(),
            pictures: Vec::new(),
            tiles_from: None,
            parts: Vec::new(),
        };
        for part in parts {
            if column.y > 0 {
                column.y += set.em(60);
            }
            let top = column.y;
            column.part(*part);
            column.parts.push(Rect::new(0, top, width, column.y - top));
        }
        column
    }

    /// How high the column is.
    pub fn height(&self) -> i32 {
        self.y
    }

    /// Writes the lines of `pieces` from `x`, in `room`, and goes below
    /// them. Returns how wide the widest line is.
    fn text(&mut self, x: i32, room: i32, pieces: &[Piece<'_>]) -> i32 {
        let lines = flow::wrapped(self.set.letters, room, pieces);
        let ends = lines.iter().filter_map(|line| line.runs.last());
        let widest = ends.map(|run| run.x + run.width).max().unwrap_or(0);
        self.lines(x, lines);
        widest
    }

    /// Writes `lines` from `x`, and goes below them.
    fn lines(&mut self, x: i32, lines: Vec<flow::Line>) {
        for line in lines {
            for run in line.runs {
                let at = (x + run.x, self.y);
                if run.underline {
                    let thick = self.set.em(12).max(self.set.theme.hairline);
                    let rect = Rect::new(at.0, self.y + line.rows - thick, run.width, thick);
                    self.items.push(Item::Bar { rect, color: run.color });
                }
                self.items.push(Item::Text {
                    at,
                    text: run.text,
                    face: run.face,
                    color: run.color,
                });
            }
            self.y += line.rows;
        }
    }

    /// Frames what `inside` writes, `aside` and `above` from the
    /// frame's sides. The frame is drawn under it.
    fn framed(
        &mut self,
        (width, line, fill): (i32, Colour, Colour),
        (aside, above): (i32, i32),
        inside: impl FnOnce(&mut Self, i32, i32),
    ) -> Rect {
        let (top, under) = (self.y, self.items.len());
        self.y += above + width;
        inside(self, aside + width, self.width - 2 * (aside + width));
        self.y += above + width;
        let rect = Rect::new(0, top, self.width, self.y - top);
        let radius = 3 * self.set.theme.hairline;
        self.items.insert(under, Item::Box { rect, radius, width, line, fill: [fill, fill] });
        rect
    }

    /// Lays out one part below what the column holds.
    fn part(&mut self, part: Part<'_>) {
        let set = self.set;
        let colors = set.theme.consent;
        let body = set.body();
        let large = set.face(118, Face::PLAIN);
        let width = self.width;
        match part {
            Part::Who { icon, words, tag } => self.who(icon, words, tag),
            Part::Sentence(words) => {
                self.text(0, width, &pieces(set, words, large, colors.instruction));
            }
            Part::Action(words) => {
                self.text(0, width, &pieces(set, words, large, colors.text));
            }
            Part::Text(words) => {
                self.text(0, width, &pieces(set, words, body, colors.text));
            }
            Part::Quiet(words) => {
                self.text(0, width, &pieces(set, words, body, colors.muted));
            }
            Part::Quote { whose, words } => self.quote(whose, words),
            Part::Line { label, value } => {
                let label = [label, ":"].concat();
                let pieces = [
                    plain(&label, body, colors.muted),
                    plain(" ", body, colors.muted),
                    plain(value, body, colors.text),
                ];
                self.text(0, width, &pieces);
            }
            Part::Flag { warns, words } => self.flag(warns, words),
            Part::Address { before, host, after } => self.address(before, host, after),
            Part::Pick { rows, picked } => self.pick(rows, picked),
            Part::Tiles { tiles, picked } => self.tiles(tiles, picked),
            Part::Laid { places, lines } => self.laid(places, lines),
            Part::Picture { size, pixels } => self.picture(size, pixels),
            Part::Tick { words, on } => self.tick(words, on),
            Part::Details { open, lines } => self.details(open, lines),
        }
    }

    /// A framed line of something to know first.
    fn flag(&mut self, warns: bool, words: &[Span<'_>]) {
        let set = self.set;
        let colors = set.theme.consent;
        let frame = (set.frame(1), colors.warn, colors.warn_soft);
        self.framed(frame, (set.em(60), set.em(40)), |column, x, room| {
            let side = set.em(125);
            let icon = if warns { Icon::Warning } else { Icon::Note };
            let rect = Rect::new(x, column.y + set.em(5), side, side);
            column.items.push(Item::icon(rect, icon));
            let taken = side + set.em(50);
            let top = column.y;
            column.text(x + taken, room - taken, &pieces(set, words, set.body(), colors.text));
            column.y = column.y.max(top + side);
        });
    }

    /// A whole address in a frame, its host bold and underlined.
    fn address(&mut self, before: &str, host: &str, after: &str) {
        let set = self.set;
        let colors = set.theme.consent;
        let face = set.face(90, Face::PLAIN);
        let around = if colors.contrast { colors.text } else { colors.muted };
        let pieces = [
            plain(before, face, around),
            Piece { underline: true, ..plain(host, Face::of(face.size, BOLD), colors.text) },
            plain(after, face, around),
        ];
        let frame = (set.frame(1), colors.border, colors.sunken);
        self.framed(frame, (set.em(65), set.em(50)), |column, x, room| {
            let lines = flow::filled(column.set.letters, room, &pieces);
            column.lines(x, lines);
        });
    }

    /// What opens the details, and each value whole while they are
    /// open.
    fn details(&mut self, open: bool, lines: &[(&str, &str)]) {
        let set = self.set;
        let colors = set.theme.consent;
        self.details_head(open);
        if !open || lines.is_empty() {
            return;
        }
        self.y += set.em(35);
        let frame = (set.frame(1), colors.border, colors.sunken);
        self.framed(frame, (set.em(60), set.em(40)), |column, x, room| {
            for (at, (label, value)) in lines.iter().enumerate() {
                column.y += if at > 0 { set.em(40) } else { 0 };
                column.text(x, room, &[plain(label, set.small(), colors.muted)]);
                column.y += set.em(20);
                column.text(x, room, &[plain(value, set.body(), colors.text)]);
            }
        });
    }

    /// The framed line that says who the client is.
    fn who(&mut self, icon: Icon<'_>, words: &[Span<'_>], tag: Option<&str>) {
        let set = self.set;
        let colors = set.theme.consent;
        let frame = (set.frame(1), colors.border, colors.sunken);
        self.framed(frame, (set.em(65), set.em(45)), |column, x, room| {
            let side = set.em(140);
            let rect = Rect::new(x, column.y + set.em(5), side, side);
            column.items.push(Item::icon(rect, icon));
            let taken = side + set.em(55);
            let mut room = room - taken;
            let top = column.y;
            if let Some(tag) = tag {
                let face = set.small();
                let wide = set.letters.width(face, tag) + set.em(110);
                let height = set.letters.rows(face);
                let rect = Rect::new(x + taken + room - wide, top, wide, height);
                column.items.push(Item::Box {
                    rect,
                    radius: height / 2,
                    width: set.theme.hairline,
                    line: colors.control,
                    fill: [colors.sunken; 2],
                });
                column.items.push(Item::Text {
                    at: (rect.x + set.em(55), top),
                    text: tag.to_owned(),
                    face,
                    color: colors.text,
                });
                room -= wide + set.em(55);
            }
            column.text(x + taken, room, &pieces(set, words, set.body(), colors.text));
            column.y = column.y.max(top + side);
        });
    }

    /// An app's own words, framed with a bar at their start.
    fn quote(&mut self, whose: &str, words: &str) {
        let set = self.set;
        let colors = set.theme.consent;
        let bar = set.theme.hairline * if colors.contrast { 5 } else { 3 };
        let frame = (set.theme.hairline, colors.border, colors.sunken);
        let rect = self.framed(frame, (set.em(70), set.em(35)), |column, x, room| {
            let (x, room) = (x + bar, room - bar);
            column.text(x, room, &[plain(whose, set.small(), colors.muted)]);
            column.y += set.em(15);
            let said = |text| plain(text, set.body(), colors.text);
            column.text(x, room, &[said("\u{201c}"), said(words), said("\u{201d}")]);
        });
        let rect = Rect { w: bar, ..rect };
        self.items.push(Item::Bar { rect, color: colors.accent });
    }

    /// The list of apps to pick one of.
    fn pick(&mut self, rows: &[Row<'_>], picked: usize) {
        let set = self.set;
        let colors = set.theme.consent;
        let frame = (set.frame(1), colors.border, colors.background);
        self.framed(frame, (set.em(20), set.em(20)), |column, x, room| {
            for (place, row) in rows.iter().enumerate() {
                column.y += if place > 0 { set.em(10) } else { 0 };
                column.row((x, room), place, row, place == picked);
            }
        });
    }

    fn row(&mut self, (x, room): (i32, i32), place: usize, row: &Row<'_>, on: bool) {
        let set = self.set;
        let colors = set.theme.consent;
        let (top, under) = (self.y, self.items.len());
        let line = set.theme.hairline;
        let (words, quiet) = match (on, colors.contrast) {
            (true, true) => (colors.on_accent, colors.on_accent),
            _ => (colors.text, colors.muted),
        };
        self.y += set.em(25) + line;
        let mut at = x + set.em(50) + line;
        let (dot, side) = (set.em(95), set.em(150));
        let dot_at = self.items.len();
        at += dot + set.em(55);
        let icon_x = at;
        if row.icon.is_some() {
            at += side + set.em(55);
        }
        let room = x + room - set.em(50) - line - at;
        let from = self.y;
        self.text(at, room, &[plain(row.name, set.body(), words)]);
        self.text(at, room, &[plain(row.says, set.small(), quiet)]);
        let height = (self.y - from).max(if row.icon.is_some() { side } else { dot });
        // Words lower than the row's icon stand in its middle.
        let lower = (height - (self.y - from)) / 2;
        for item in &mut self.items[dot_at..] {
            if let Item::Text { at, .. } = item {
                at.1 += lower;
            }
        }
        self.y = from + height + set.em(25) + line;
        let middle = |side: i32| from + (height - side) / 2;
        let dot_line = if on && colors.contrast { words } else { colors.control };
        let radio = Rect::new(x + set.em(50) + line, middle(dot), dot, dot);
        self.items.push(Item::Radio { rect: radio, on, line: dot_line });
        if let Some(icon) = row.icon {
            let rect = Rect::new(icon_x, middle(side), side, side);
            // The row that is picked is the accent's color in high
            // contrast, which would hide an icon drawn in it.
            if on && colors.contrast {
                let fill = [colors.background; 2];
                let (radius, width) = (2 * line, 0);
                let ground = rect.grown(2 * line);
                self.items.push(Item::Box { rect: ground, radius, width, line: fill[0], fill });
            }
            self.items.push(Item::icon(rect, icon));
        }
        let rect = Rect::new(x, top, self.width - 2 * x, self.y - top);
        let under_it = |line, fill| {
            let (radius, width) = (3 * set.theme.hairline, set.theme.hairline);
            Item::Box { rect, radius, width, line, fill }
        };
        let ground = if on {
            under_it(colors.picked_border, colors.picked)
        } else {
            let hover = under_it(colors.row_hover_border, colors.row_hover);
            Item::Lit { spot: Spot::Row(place), on: Box::new(hover), off: None }
        };
        self.items.insert(under, ground);
        self.spots.push((Spot::Row(place), rect));
    }

    /// What there is to pick by its picture, as many side by side as have
    /// the room, and three at the most.
    fn tiles(&mut self, tiles: &[Tile<'_>], picked: usize) {
        let (gap, least) = (self.set.em(50), self.set.em(900));
        let across = ((self.width + gap) / (least + gap)).clamp(1, 3);
        let wide = (self.width - (across - 1) * gap) / across;
        self.tiles_from.get_or_insert(self.y);
        let top = self.y;
        for (place, tile) in tiles.iter().enumerate() {
            let (row, column) = (place as i32 / across, place as i32 % across);
            let high = self.tile_rows(wide);
            let at = (column * (wide + gap), top + row * (high + gap));
            self.tile(Rect::new(at.0, at.1, wide, high), place, tile, place == picked);
            self.y = at.1 + high;
        }
    }

    /// The width and the height of a picture in a tile `wide` wide: as a
    /// screen is.
    fn tile_picture(&self, wide: i32) -> (i32, i32) {
        let width = wide - 2 * self.set.em(45);
        (width, width * 10 / 16)
    }

    fn tile_rows(&self, wide: i32) -> i32 {
        let set = self.set;
        let words = set.letters.rows(set.body()) + set.letters.rows(set.small());
        2 * set.em(45) + self.tile_picture(wide).1 + set.em(35) + words
    }

    /// A tile in `rect`: the place of its picture, and below it a round
    /// button, its name and what more there is to say, each on a line.
    fn tile(&mut self, rect: Rect, place: usize, tile: &Tile<'_>, on: bool) {
        let set = self.set;
        let colors = set.theme.consent;
        let (words, quiet) = match (on, colors.contrast) {
            (true, true) => (colors.on_accent, colors.on_accent),
            _ if tile.off => (colors.muted, colors.muted),
            _ => (colors.text, colors.muted),
        };
        let boxed = |line, fill| {
            let (radius, width) = (3 * set.theme.hairline, set.theme.hairline);
            Item::Box { rect, radius, width, line, fill }
        };
        self.items.push(if on {
            boxed(colors.picked_border, colors.picked)
        } else {
            let hover = boxed(colors.row_hover_border, colors.row_hover);
            let still = boxed(colors.border, [colors.background; 2]);
            Item::Lit { spot: Spot::Row(place), on: Box::new(hover), off: Some(Box::new(still)) }
        });
        let pad = set.em(45);
        let (wide, high) = self.tile_picture(rect.w);
        let picture = Rect::new(rect.x + pad, rect.y + pad, wide, high);
        let fill = [colors.sunken; 2];
        self.items.push(Item::Box { rect: picture, radius: 0, width: 0, line: fill[0], fill });
        self.pictures.push(picture);
        let (dot, y) = (set.em(95), picture.bottom() + set.em(35));
        let rows = set.letters.rows(set.body());
        let radio = Rect::new(picture.x, y + (rows - dot) / 2, dot, dot);
        let radio_line = if on && colors.contrast { words } else { colors.control };
        self.items.push(Item::Radio { rect: radio, on, line: radio_line });
        let x = radio.right() + set.em(40);
        for (y, said, face, color) in
            [(y, tile.name, set.body(), words), (y + rows, tile.says, set.small(), quiet)]
        {
            if let Some(said) = fitted(set.letters, face, picture.right() - x, said) {
                let text = said.into_owned();
                self.items.push(Item::Text { at: (x, y), text, face, color });
            }
        }
        self.spots.push((Spot::Row(place), rect));
    }

    /// A screen as wide as a third of a card, the places on it with the
    /// names of what goes there, and a line for each.
    fn laid(&mut self, places: &[(Place, &str)], lines: &[Vec<Span<'_>>]) {
        let set = self.set;
        let colors = set.theme.consent;
        let (wide, gap) = (set.em(1300).min(self.width), set.em(100));
        let screen = Rect::new(0, self.y, wide, wide * 10 / 16);
        let (radius, width) = (3 * set.theme.hairline, set.frame(1));
        let fill = [colors.sunken; 2];
        self.items.push(Item::Box { rect: screen, radius, width, line: colors.control, fill });
        let apart = set.em(20);
        let inside = screen.grown(-(width + apart / 2));
        // A window is the color of what is picked, as on a screen of its own.
        let words = if colors.contrast { colors.on_accent } else { colors.text };
        for (place, name) in places {
            let across = |share: i32| inside.x + inside.w * share / WHOLE;
            let down = |share: i32| inside.y + inside.h * share / WHOLE;
            let (x, y) = (across(place.left), down(place.top));
            let rect = Rect::new(x, y, across(place.right) - x, down(place.bottom) - y);
            let rect = rect.grown(-(apart / 2));
            let (radius, width) = (2 * set.theme.hairline, set.frame(1));
            let (line, fill) = (colors.picked_border, colors.picked);
            self.items.push(Item::Box { rect, radius, width, line, fill });
            let face = set.small();
            let room = rect.w - 2 * (width + set.em(20));
            if let Some(name) = fitted(set.letters, face, room, name) {
                let text = name.into_owned();
                let x = rect.x + (rect.w - set.letters.width(face, &text)) / 2;
                let y = rect.y + (rect.h - set.letters.rows(face)) / 2;
                self.items.push(Item::Text { at: (x, y), text, face, color: words });
            }
        }
        let beside = wide + gap;
        let (x, room) = if self.width - beside >= set.em(1200) {
            (beside, self.width - beside)
        } else {
            self.y = screen.bottom() + set.em(50);
            (0, self.width)
        };
        for (at, line) in lines.iter().enumerate() {
            self.y += if at > 0 { set.em(30) } else { 0 };
            self.text(x, room, &pieces(set, line, set.body(), colors.text));
        }
        self.y = self.y.max(screen.bottom());
    }

    /// The picture `pixels`, `size` large, whole in a frame: no wider than the
    /// column and no higher than three quarters of that, so that the words
    /// around it show with it.
    fn picture(&mut self, size: (i32, i32), pixels: &[u8]) {
        let set = self.set;
        let colors = set.theme.consent;
        let line = set.frame(1);
        let room = (self.width - 2 * line, (self.width - 2 * line) * 3 / 4);
        let (wide, high) = within(size, room);
        let around = Rect::new(0, self.y, wide + 2 * line, high + 2 * line);
        let fill = [colors.sunken; 2];
        self.items.push(Item::Box {
            rect: around,
            radius: 0,
            width: line,
            line: colors.control,
            fill,
        });
        if let Some(pixels) = made(pixels, size, (wide, high)) {
            self.items.push(Item::Shown { rect: around.grown(-line), pixels });
        }
        self.y = around.bottom();
    }

    /// The box to tick and what it says.
    fn tick(&mut self, words: &str, on: bool) {
        let set = self.set;
        let colors = set.theme.consent;
        let (top, room) = (self.y, set.em(20));
        let side = set.em(105);
        let taken = room + side + set.em(50);
        self.y += room;
        let from = self.y;
        let said = [plain(words, set.body(), colors.text)];
        let wide = self.text(taken, self.width - taken - room, &said);
        let rows = set.letters.rows(set.body());
        self.y = self.y.max(from + side) + room;
        let rect = Rect::new(room, from + (rows - side).max(0) / 2, side, side);
        let empty = |line| {
            let (radius, width) = (2 * set.theme.hairline, set.theme.hairline);
            Box::new(Item::Box { rect, radius, width, line, fill: [colors.background; 2] })
        };
        let (on_it, off) = (empty(colors.hover_border), Some(empty(colors.control)));
        self.items.push(Item::Lit { spot: Spot::Tick, on: on_it, off });
        if on {
            self.items.push(Item::Tick { rect });
        }
        self.spots.push((Spot::Tick, Rect::new(0, top, taken + wide + room, self.y - top)));
    }

    /// The triangle and the word that open the details.
    fn details_head(&mut self, open: bool) {
        let set = self.set;
        let colors = set.theme.consent;
        let (face, room) = (set.body(), set.em(20));
        let (top, rows) = (self.y, set.letters.rows(face));
        let side = set.em(60);
        let at = (room + side + set.em(45), top + room);
        let wide = set.letters.width(face, DETAILS);
        self.items.push(Item::Triangle {
            rect: Rect::new(room, at.1 + (rows - side) / 2, side, side),
            open,
        });
        let color = colors.link;
        self.items.push(Item::Text { at, text: DETAILS.to_owned(), face, color });
        let line = set.theme.hairline;
        let rect = Rect::new(at.0, at.1 + rows - line, wide, line);
        let on = Box::new(Item::Bar { rect, color });
        self.items.push(Item::Lit { spot: Spot::Details, on, off: None });
        self.y += rows + 2 * room;
        self.spots.push((Spot::Details, Rect::new(0, top, at.0 + wide + room, self.y - top)));
    }
}
