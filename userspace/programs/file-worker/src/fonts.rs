// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Fonts: a few lines of text set in the font itself. TrueType and OpenType
//! with either kind of outlines, and the first face of a collection, by
//! `skrifa`; `tiny-skia` fills the outlines. WOFF is not read.
//!
//! Letters are set one after the other by the character map and their
//! advances, without shaping or kerning. The text is black on nothing, so
//! that a window can put any color under it.

use std::panic::{self, AssertUnwindSafe};

use file_inside::{Look, Pixels};
use file_work::inside::{Fact, Nothing, Picture, Preview, SIDE_MAX};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

use crate::given::Given;
use crate::songs::word;

/// The largest font file that is read, in bytes.
const FILE_MAX: u64 = 64 << 20;

/// The units that an em has here, whatever the font's own are.
const EM: f32 = 1000.0;

/// The most lines and curves of one glyph, and of all that are drawn.
const GLYPH_SEGMENTS: usize = 20_000;
const SEGMENTS: usize = 200_000;

/// The farthest from its place that a glyph may reach.
const FAR: f32 = 8.0 * EM;

const PANGRAM: &str = "The quick brown fox jumps over the lazy dog";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const DIGITS: &str = "0123456789";

/// How many letters of a font without Latin ones are shown, and how many of
/// them are in a line.
const OTHERS: usize = 60;
const LINE: usize = 20;

/// Whether a file that begins with `start` is a font, though maybe a broken
/// one.
#[must_use]
pub fn is_one(start: &[u8]) -> bool {
    // A collection, or a font with a sane number of tables.
    let tables = start.get(4..6).and_then(|two| two.try_into().ok()).map(u16::from_be_bytes);
    start.starts_with(b"ttcf")
        || matches!(start.get(..4), Some(b"\0\x01\0\0" | b"OTTO" | b"true"))
            && tables.is_some_and(|tables| (1..=512).contains(&tables))
}

/// The outline of a glyph, placed `across` from the line's start, with the
/// upward direction turned downward.
struct Pen<'a> {
    path: &'a mut PathBuilder,
    across: f32,
    /// How many segments may still be drawn.
    left: usize,
    is_sound: bool,
}

impl Pen<'_> {
    /// Where the points are, if they are near and there is room for them.
    fn places<const N: usize>(&mut self, points: [(f32, f32); N]) -> Option<[(f32, f32); N]> {
        let is_near = |&(x, y): &(f32, f32)| x.abs() <= FAR && y.abs() <= FAR;
        if self.left == 0 || !points.iter().all(is_near) {
            self.is_sound = false;
            return None;
        }
        self.left -= 1;
        Some(points.map(|(x, y)| (x + self.across, -y)))
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        if let Some([(x, y)]) = self.places([(x, y)]) {
            self.path.move_to(x, y);
        }
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if let Some([(x, y)]) = self.places([(x, y)]) {
            self.path.line_to(x, y);
        }
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        if let Some([(cx0, cy0), (x, y)]) = self.places([(cx0, cy0), (x, y)]) {
            self.path.quad_to(cx0, cy0, x, y);
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        if let Some([(a, b), (c, d), (x, y)]) = self.places([(cx0, cy0), (cx1, cy1), (x, y)]) {
            self.path.cubic_to(a, b, c, d, x, y);
        }
    }

    fn close(&mut self) {
        self.path.close();
    }
}

/// A line of text set in the font: its outline, if it has any, and how far
/// it reaches, in [`EM`]s of 1000.
struct Line {
    path: Option<Path>,
    advance: f32,
}

/// The font and the segments that may still be drawn of it.
struct Setter<'a> {
    font: FontRef<'a>,
    left: usize,
}

impl Setter<'_> {
    fn line(&mut self, text: &str) -> Result<Line, Nothing> {
        let size = Size::new(EM);
        let charmap = self.font.charmap();
        let metrics = self.font.glyph_metrics(size, LocationRef::default());
        let outlines = self.font.outline_glyphs();
        let mut path = PathBuilder::new();
        let mut advance = 0.0;
        for glyph in text.chars().map(|c| charmap.map(c).unwrap_or_default()) {
            if let Some(outline) = outlines.get(glyph) {
                let most = self.left.min(GLYPH_SEGMENTS);
                let mut pen = Pen { path: &mut path, across: advance, left: most, is_sound: true };
                let settings = DrawSettings::unhinted(size, LocationRef::default());
                // A glyph that cannot be drawn leaves its room empty.
                let drawn = outline.draw(settings, &mut pen);
                let Pen { left, is_sound, .. } = pen;
                self.left -= most - left;
                if !is_sound && self.left == 0 {
                    return Err(Nothing::TooLarge);
                }
                if !is_sound || drawn.is_err() {
                    path.close();
                }
            }
            let width = metrics.advance_width(glyph).unwrap_or_default();
            advance += width.clamp(0.0, FAR);
        }
        Ok(Line { path: path.finish(), advance })
    }

    /// The name of the font for `id`, in English if it has it so.
    fn name(&self, id: StringId) -> Option<String> {
        let name = self.font.localized_strings(id).english_or_first()?;
        word(&name.chars().take(256).collect::<String>())
    }

    /// The family and the style, and the full name where it says more.
    fn facts(&self) -> Vec<Fact> {
        let family = self.name(StringId::TYPOGRAPHIC_FAMILY_NAME);
        let family = family.or_else(|| self.name(StringId::FAMILY_NAME));
        let style = self.name(StringId::TYPOGRAPHIC_SUBFAMILY_NAME);
        let style = style.or_else(|| self.name(StringId::SUBFAMILY_NAME));
        let Some(family) = family else { return Vec::new() };
        let both = style.map_or_else(|| family.clone(), |style| format!("{family} {style}"));
        let both = word(&both).unwrap_or_default();
        let full = self.name(StringId::FULL_NAME).filter(|full| *full != both);
        full.map(Fact::Title).into_iter().chain([Fact::Font(both)]).collect()
    }

    /// Whether the font has the Latin letters that the sample is made of.
    fn is_latin(&self) -> bool {
        let charmap = self.font.charmap();
        "Aaeo".chars().all(|letter| charmap.map(letter).is_some())
    }

    /// The first letters that the character map has.
    fn others(&self, most: usize) -> Vec<char> {
        let mappings = self.font.charmap().mappings();
        // A map may name the same many thousand times.
        let letters = mappings.take(0x1_0000).filter_map(|(code, _)| char::from_u32(code));
        letters.filter(|c| !c.is_whitespace() && !c.is_control()).take(most).collect()
    }

    /// The lines of the sample, each with its size against the first.
    fn sample(&mut self) -> Result<Vec<(Line, f32)>, Nothing> {
        let texts: Vec<(String, f32)> = if self.is_latin() {
            let lines = [(PANGRAM, 0.5), (PANGRAM, 0.7), (PANGRAM, 1.0)];
            let lines = lines.into_iter().chain([(UPPER, 1.2), (LOWER, 1.2), (DIGITS, 1.2)]);
            lines.map(|(text, size)| (text.to_owned(), size)).collect()
        } else {
            let letters = self.others(OTHERS);
            letters.chunks(LINE).map(|line| (line.iter().collect(), 1.2)).collect()
        };
        texts.into_iter().map(|(text, size)| Ok((self.line(&text)?, size))).collect()
    }
}

/// Fills `line` into `pixmap` at `size` pixels an em, its baseline starting
/// at (`x`, `y`).
fn fill(pixmap: &mut Pixmap, line: &Line, size: f32, x: f32, y: f32) {
    let Some(path) = &line.path else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    let at = Transform::from_row(size / EM, 0.0, 0.0, size / EM, x, y);
    pixmap.fill_path(path, &paint, FillRule::Winding, at, None);
}

fn pixels(pixmap: Pixmap) -> Pixels {
    let picture = Picture { width: pixmap.width(), height: pixmap.height(), frames: Vec::new() };
    Pixels { picture, bytes: pixmap.take() }
}

/// `side` as pixels of a picture's side.
fn sides(side: u32) -> u16 {
    // No picture has longer sides.
    u16::try_from(side.clamp(1, SIDE_MAX)).unwrap_or(u16::MAX)
}

/// The sample, as wide as `side` and no higher.
fn sheet(lines: &[(Line, f32)], side: u32) -> Option<Pixels> {
    let side = sides(side);
    let width = f32::from(side);
    let margin = width / 40.0;
    let widest = lines.iter().map(|(line, size)| line.advance * size / EM).fold(1.0, f32::max);
    // The size of the first line's kind at which the widest line fits.
    let mut unit = (width - 2.0 * margin) / widest;
    // Each line has its size and a third of it again.
    let ems: f32 = lines.iter().map(|(_, size)| size * 4.0 / 3.0).sum();
    unit = unit.min((width - 2.0 * margin) / ems.max(1.0));
    let height = (ems * unit + 2.0 * margin).ceil().clamp(1.0, width);
    // Clamped to a side just above, so the cast cannot truncate.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
    let mut pixmap = Pixmap::new(side.into(), height as u32)?;
    let mut top = margin;
    for (line, size) in lines {
        let size = size * unit;
        fill(&mut pixmap, line, size, margin, top + size);
        top += size * 4.0 / 3.0;
    }
    Some(pixels(pixmap))
}

/// `line` in the middle of a square of `side`.
fn square(line: &Line, side: u32) -> Option<Pixels> {
    let side = sides(side);
    let bounds = line.path.as_ref()?.bounds();
    let width = f32::from(side);
    let size = width * 0.75 * EM / bounds.width().max(bounds.height()).max(1.0);
    let x = width / 2.0 - (bounds.left() + bounds.width() / 2.0) * size / EM;
    let y = width / 2.0 - (bounds.top() + bounds.height() / 2.0) * size / EM;
    let mut pixmap = Pixmap::new(side.into(), side.into())?;
    fill(&mut pixmap, line, size, x, y);
    Some(pixels(pixmap))
}

/// What `work` makes of the font in the file `given`.
fn with<T>(
    given: &mut Given,
    work: impl FnOnce(&mut Setter<'_>) -> Result<T, Nothing>,
) -> Result<T, Nothing> {
    let file = given.whole(FILE_MAX)?;
    panic::catch_unwind(AssertUnwindSafe(|| {
        let font = FontRef::from_index(&file, 0).map_err(|_| Nothing::Damaged)?;
        work(&mut Setter { font, left: SEGMENTS })
    }))
    .unwrap_or(Err(Nothing::Damaged))
}

/// "Aa" in the font, or its first two letters.
///
/// # Errors
///
/// Why there is none.
pub fn picture(mut given: Given, side: u32) -> Result<Pixels, Nothing> {
    with(&mut given, |setter| {
        let text: String =
            if setter.is_latin() { "Aa".into() } else { setter.others(2).into_iter().collect() };
        square(&setter.line(&text)?, side).ok_or(Nothing::Damaged)
    })
}

/// The font's names and a sample of it.
///
/// # Errors
///
/// Why there is nothing.
pub fn preview(mut given: Given, side: u32) -> Result<Look, Nothing> {
    with(&mut given, |setter| {
        let facts = setter.facts();
        let lines = setter.sample()?;
        // A font that draws nothing still has its names.
        let drawn = lines.iter().any(|(line, _)| line.path.is_some());
        let sheet = if drawn { sheet(&lines, side) } else { None };
        if facts.is_empty() && sheet.is_none() {
            return Err(Nothing::Damaged);
        }
        let (picture, pixels) =
            sheet.map_or((None, Vec::new()), |sheet| (Some(sheet.picture), sheet.bytes));
        let preview = Preview { facts, picture, ..Preview::default() };
        Ok(Look { preview, pixels, names: Vec::new() })
    })
}

#[cfg(test)]
mod tests {
    use file_work::inside::{Fact, Nothing};

    use super::{is_one, picture, preview};
    use crate::given::tests::given;

    fn words(numbers: &[u16]) -> Vec<u8> {
        numbers.iter().flat_map(|number| number.to_be_bytes()).collect()
    }

    fn longs(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|number| number.to_be_bytes()).collect()
    }

    /// A TrueType font whose letters `letters` are all one square of half an
    /// em.
    fn font(letters: &[char]) -> Vec<u8> {
        // Version, units an em, bounds and, at its end, short places.
        let mut head = longs(&[0x0001_0000, 0, 0, 0x5f0f_3cf5]);
        head.extend(words(&[0, 1000]));
        head.extend([0; 16]);
        head.extend(words(&[0, 0, 500, 500, 0, 8, 2, 0, 0]));
        let mut hhea = longs(&[0x0001_0000]);
        hhea.extend(words(&[800, 0xff38, 0]));
        hhea.extend([0; 24]);
        hhea.extend(words(&[2]));
        let maxp = [longs(&[0x0000_5000]), words(&[2])].concat();
        let hmtx = words(&[600, 0, 600, 0]);
        // One contour of four points on the curve.
        let mut glyf = words(&[1, 0, 0, 500, 500, 3, 0]);
        glyf.extend([1; 4]);
        glyf.extend(words(&[0, 500, 0, 0xfe0c, 0, 0, 500, 0]));
        // The first glyph is empty.
        let loca = words(&[0, 0, u16::try_from(glyf.len() / 2).unwrap()]);
        let count = u32::try_from(letters.len()).unwrap();
        let mut cmap = words(&[0, 1, 3, 10]);
        cmap.extend(longs(&[12]));
        cmap.extend(words(&[12, 0]));
        cmap.extend(longs(&[16 + 12 * count, 0, count]));
        for &letter in letters {
            cmap.extend(longs(&[letter.into(), letter.into(), 1]));
        }
        let names = [(1, "Square"), (2, "Regular"), (4, "Square One")];
        let mut name = words(&[0, 3, 6 + 12 * 3]);
        let mut strings = Vec::new();
        for (id, value) in names {
            let value = words(&value.encode_utf16().collect::<Vec<_>>());
            let length = u16::try_from(value.len()).unwrap();
            let at = u16::try_from(strings.len()).unwrap();
            name.extend(words(&[3, 1, 0x409, id, length, at]));
            strings.extend(value);
        }
        name.extend(strings);
        let tables = [
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
            (*b"name", name),
        ];
        let mut out = longs(&[0x0001_0000]);
        out.extend(words(&[8, 128, 3, 0]));
        let mut at = 12 + 16 * tables.len();
        let mut bodies = Vec::new();
        for (tag, table) in tables {
            out.extend(tag);
            let place = u32::try_from(at).unwrap();
            out.extend(longs(&[0, place, u32::try_from(table.len()).unwrap()]));
            let padded = table.len().next_multiple_of(4);
            at += padded;
            bodies.extend(&table);
            bodies.resize(bodies.len() + padded - table.len(), 0);
        }
        out.extend(bodies);
        out
    }

    fn latin() -> Vec<u8> {
        font(&('!'..='z').collect::<Vec<_>>())
    }

    #[test]
    fn a_font_says_its_names_and_shows_a_sample_on_nothing() {
        let look = preview(given("a.ttf", &latin()), 400).unwrap();
        let facts = [Fact::Title("Square One".into()), Fact::Font("Square Regular".into())];
        assert_eq!(look.preview.facts, facts);
        let shown = look.preview.picture.unwrap();
        assert_eq!(shown.width, 400);
        assert!((50..=400).contains(&shown.height), "{shown:?}");
        assert_eq!(shown.bytes(), Some(look.pixels.len()));
        // Black, and nothing where no letter is.
        assert!(look.pixels.chunks(4).all(|pixel| pixel[..3] == [0; 3]));
        assert_eq!(look.pixels[3], 0);
        assert!(look.pixels.chunks(4).any(|pixel| pixel[3] == 255));
    }

    #[test]
    fn a_small_picture_has_two_letters_in_its_middle() {
        let pixels = picture(given("a.ttf", &latin()), 64).unwrap();
        assert_eq!((pixels.picture.width, pixels.picture.height), (64, 64));
        let alpha = |x: usize, y: usize| pixels.bytes[(y * 64 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(16, 32), 255);
        assert_eq!(alpha(48, 32), 255);
    }

    #[test]
    fn a_font_without_latin_letters_shows_those_it_has() {
        let greek = font(&['α', 'β', 'γ']);
        assert!(preview(given("a.ttf", &greek), 200).unwrap().preview.picture.is_some());
        assert!(picture(given("a.ttf", &greek), 32).is_ok());
        let empty = font(&[]);
        let look = preview(given("a.ttf", &empty), 200).unwrap();
        assert!(look.preview.picture.is_none());
        assert_eq!(picture(given("a.ttf", &empty), 32), Err(Nothing::Damaged));
    }

    #[test]
    fn what_is_no_font_is_not_taken_for_one() {
        assert!(is_one(&latin()) && is_one(b"ttcf") && is_one(b"OTTO\0\x09"));
        assert!(!is_one(b"\0\x01\0\0\0\0") && !is_one(b"wOFF\0\x01\0\0") && !is_one(b"text"));
        assert_eq!(picture(given("a.ttf", b"OTTO\0\x09"), 32), Err(Nothing::Damaged));
    }

    #[test]
    fn a_broken_font_never_panics() {
        let file = font(&['A', 'a', 'e', 'o']);
        let read = |bytes: &[u8]| {
            let _ = preview(given("a.ttf", bytes), 24);
            let _ = picture(given("a.ttf", bytes), 8);
        };
        for cut in 0..file.len() {
            read(&file[..cut]);
        }
        let mut broken = file.clone();
        for at in 0..file.len() {
            for byte in [0, 1, 0x7f, 0xff] {
                broken[at] = byte;
                read(&broken);
            }
            broken[at] = file[at];
        }
    }
}
