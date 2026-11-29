// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Fonts, and the letters drawn from them (ADR 0864).
//!
//! The fonts are the files beneath `/system/resources/fonts`, read once
//! when the terminal starts. cosmic-text finds the font a piece of text
//! is in and its glyphs (the typeface the terminal is set in first, and
//! for a character it lacks, any other font that has it); swash draws
//! each glyph once at each size, and the drawing is kept.
//!
//! Text is shaped a cell at a time: a character and what combines with
//! it. So a letter stands where its cell is whatever stands beside it,
//! and the typeface's ligatures, which join the letters of `->` and the
//! like into one shape, are not made. A tab's name is shaped as a line,
//! with the ligatures turned off, so that it reads as the text does.
//!
//! [`Letters`] is what the painter asks of this module, so that its
//! tests draw with shapes of their own and need no font. What is here
//! is checked by the boot test that reads the terminal's window off the
//! screen (`desktop-terminal`): the fonts are in the image, not in the
//! source tree.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::{fs, io};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FeatureTag, FontFeatures, FontSystem, Metrics, Shaping, Style,
    SwashCache, SwashContent, Weight, fontdb,
};
use window_frame::{Canvas, Colour, Rect};

/// Where the image keeps its fonts, a directory for each typeface.
pub const FONTS: &str = "/system/resources/fonts";

/// The typeface the terminal is set in.
pub const FAMILY: &str = "JetBrains Mono";

/// How many times its text's size a row of the terminal is high.
const ROW: f32 = 1.5;

/// How many shaped pieces of text are kept before the kept ones are let
/// go: more than a screen of different letters in every face.
const KEPT_MOST: usize = 8192;

/// How deep beneath [`FONTS`] font files are looked for: the typeface's
/// directory, and one more for a typeface that sorts its files.
const DEPTH: u32 = 3;

/// Which of a typeface's faces text is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Face {
    /// The bold face.
    pub bold: bool,
    /// The italic face.
    pub italic: bool,
}

/// What a cell's character is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    /// The face.
    pub face: Face,
    /// How high the text is, in pixels.
    pub size: f32,
    /// The colour.
    pub colour: Colour,
}

/// The cell of a size of text, in pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// How wide a cell is: a letter's advance, to a whole pixel.
    pub width: i32,
    /// How high a row is.
    pub height: i32,
    /// How far beneath a row's top its letters stand.
    pub baseline: i32,
}

/// What draws text for the painter.
pub trait Letters {
    /// The cell of text `size` pixels high.
    fn cell(&mut self, size: f32) -> Cell;

    /// Draws `text`, a cell's character and what combines with it,
    /// with `ink` into the cell whose top left corner is `at` and which
    /// is `span` pixels wide (two cells, for a wide character).
    fn letter(&mut self, canvas: &mut Canvas<'_>, at: (i32, i32), span: i32, text: &str, ink: Ink);

    /// How wide `text` is as a name, `size` pixels high.
    fn name_width(&mut self, text: &str, size: f32) -> i32;

    /// Draws the name `text` in `colour` from `at`, its left end on the
    /// line its letters stand on, in no more than `room` pixels: a name
    /// that is wider ends in an ellipsis.
    fn name(
        &mut self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        room: i32,
        text: &str,
        size: f32,
        colour: Colour,
    );
}

/// A glyph of a shaped piece of text: which drawing, and where from the
/// text's left end on the line its letters stand on.
#[derive(Clone, Copy, Debug)]
struct Placed {
    key: CacheKey,
    x: i32,
    y: i32,
    /// The byte of the text its cluster starts at.
    start: usize,
    /// Where the glyph ends, from the text's left end.
    end: f32,
}

/// A shaped piece of text.
#[derive(Debug)]
struct Shaped {
    glyphs: Vec<Placed>,
    /// How wide it is.
    width: f32,
    /// How far beneath the line's top its letters stand.
    baseline: f32,
}

/// What a shaped piece of text is kept by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Kept {
    text: Box<str>,
    face: Face,
    size: u32,
    line: bool,
}

/// The image's fonts and what has been drawn from them.
pub struct Fonts {
    system: FontSystem,
    drawn: SwashCache,
    shaped: HashMap<Kept, Rc<Shaped>>,
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fonts").field("shaped", &self.shaped.len()).finish_non_exhaustive()
    }
}

/// The locale cosmic-text chooses between fonts by, as BCP 47 writes
/// it, from `LANG`'s (`de_DE.UTF-8` is `de-DE`); American English
/// without one.
fn locale_of(lang: Option<&str>) -> String {
    let name = lang.and_then(|lang| lang.split(['.', '@']).next()).unwrap_or_default();
    match name {
        "" | "C" | "POSIX" => "en-US".to_string(),
        name => name.replace('_', "-"),
    }
}

/// Reads every font file beneath `folder`, no deeper than `depth`
/// directories, into `fonts`. A file that cannot be read is an error;
/// one that is no font is left out by the database.
fn read_fonts(folder: &Path, depth: u32, fonts: &mut fontdb::Database) -> io::Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            if depth > 1 {
                read_fonts(&path, depth - 1, fonts)?;
            }
            continue;
        }
        let font = path.extension().is_some_and(|ext| {
            ["ttf", "otf", "ttc"].iter().any(|known| ext.eq_ignore_ascii_case(known))
        });
        if font {
            fonts.load_font_data(fs::read(&path)?);
        }
    }
    Ok(())
}

impl Fonts {
    /// The fonts beneath `folder`.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read, or holds no face of [`FAMILY`]:
    /// the terminal has nothing to show text in.
    pub fn load(folder: &Path) -> io::Result<Fonts> {
        let mut fonts = fontdb::Database::new();
        read_fonts(folder, DEPTH, &mut fonts)?;
        let found = fonts.faces().any(|face| face.families.iter().any(|(name, _)| name == FAMILY));
        if !found {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no {FAMILY} font in {}", folder.display()),
            ));
        }
        fonts.set_monospace_family(FAMILY);
        let locale = locale_of(std::env::var("LANG").ok().as_deref());
        Ok(Fonts {
            system: FontSystem::new_with_locale_and_db(locale, fonts),
            drawn: SwashCache::new(),
            shaped: HashMap::new(),
        })
    }

    /// `text` shaped in `face` at `size`; as a line, without the
    /// typeface's ligatures, or as a cell's.
    fn shaped(&mut self, text: &str, face: Face, size: f32, line: bool) -> Rc<Shaped> {
        let kept = Kept { text: text.into(), face, size: size.to_bits(), line };
        if let Some(shaped) = self.shaped.get(&kept) {
            return Rc::clone(shaped);
        }
        if self.shaped.len() >= KEPT_MOST {
            self.shaped.clear();
            self.drawn.image_cache.clear();
        }
        let shaped = Rc::new(self.shape(text, face, size));
        self.shaped.insert(kept, Rc::clone(&shaped));
        shaped
    }

    /// Shapes `text` in `face` at `size` as one line.
    fn shape(&mut self, text: &str, face: Face, size: f32) -> Shaped {
        let mut features = FontFeatures::new();
        features.disable(FeatureTag::STANDARD_LIGATURES);
        features.disable(FeatureTag::CONTEXTUAL_LIGATURES);
        features.disable(FeatureTag::CONTEXTUAL_ALTERNATES);
        let attrs = Attrs::new()
            .family(Family::Name(FAMILY))
            .weight(if face.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if face.italic { Style::Italic } else { Style::Normal })
            .font_features(features);
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, (size * ROW).round()));
        buffer.set_size(None, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        let mut shaped = Shaped { glyphs: Vec::new(), width: 0.0, baseline: 0.0 };
        // One line: the text has no line ends, and nothing wraps it.
        if let Some(run) = buffer.layout_runs().next() {
            shaped.width = run.line_w;
            shaped.baseline = run.line_y;
            for glyph in run.glyphs {
                // Whole pixels, so that a letter is the same drawing in
                // every cell.
                let x = (glyph.x + glyph.font_size * glyph.x_offset).round();
                let y = (glyph.y - glyph.font_size * glyph.y_offset).round();
                let (key, ..) = CacheKey::new(
                    glyph.font_id,
                    glyph.glyph_id,
                    glyph.font_size,
                    (0.0, 0.0),
                    glyph.font_weight,
                    glyph.cache_key_flags,
                );
                shaped.glyphs.push(Placed {
                    key,
                    x: x as i32,
                    y: y as i32,
                    start: glyph.start,
                    end: glyph.x + glyph.w,
                });
            }
        }
        shaped
    }

    /// Draws `glyphs` in `colour`, the left end of their text at `pen`
    /// on the line its letters stand on.
    fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        pen: (i32, i32),
        glyphs: &[Placed],
        colour: Colour,
    ) {
        for placed in glyphs {
            let Some(image) = self.drawn.get_image(&mut self.system, placed.key) else {
                continue;
            };
            let rect = Rect::new(
                pen.0 + placed.x + image.placement.left,
                pen.1 + placed.y - image.placement.top,
                image.placement.width as i32,
                image.placement.height as i32,
            );
            match image.content {
                SwashContent::Mask => canvas.mask(rect, &image.data, colour),
                SwashContent::Color => canvas.picture(rect, &image.data),
                // Not asked for: glyphs are drawn as plain cover.
                SwashContent::SubpixelMask => {}
            }
        }
    }
}

impl Letters for Fonts {
    fn cell(&mut self, size: f32) -> Cell {
        let shaped = self.shaped("M", Face::default(), size, false);
        Cell {
            width: (shaped.width.round() as i32).max(1),
            height: ((size * ROW).round() as i32).max(1),
            baseline: shaped.baseline.round() as i32,
        }
    }

    fn letter(&mut self, canvas: &mut Canvas<'_>, at: (i32, i32), span: i32, text: &str, ink: Ink) {
        let baseline = self.cell(ink.size).baseline;
        let shaped = self.shaped(text, ink.face, ink.size, false);
        // The typeface's own letters are a cell wide to within a pixel
        // and start at the cell's edge; another font's stand in the
        // middle of theirs.
        let aside = ((span as f32 - shaped.width) / 2.0).round() as i32;
        self.draw(canvas, (at.0 + aside, at.1 + baseline), &shaped.glyphs, ink.colour);
    }

    fn name_width(&mut self, text: &str, size: f32) -> i32 {
        self.shaped(text, Face::default(), size, true).width.ceil() as i32
    }

    fn name(
        &mut self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        room: i32,
        text: &str,
        size: f32,
        colour: Colour,
    ) {
        let whole = self.shaped(text, Face::default(), size, true);
        if whole.width.ceil() as i32 <= room {
            self.draw(canvas, at, &whole.glyphs, colour);
            return;
        }
        let ellipsis = self.shaped("\u{2026}", Face::default(), size, true);
        let left = room as f32 - ellipsis.width;
        // The clusters that fit before the ellipsis, without the blanks
        // the cut would leave before it.
        let cut = whole
            .glyphs
            .iter()
            .find(|glyph| glyph.end > left)
            .map_or(text.len(), |glyph| glyph.start);
        let kept = text[..cut].trim_end();
        let fits = whole.glyphs.iter().take_while(|glyph| glyph.start < kept.len()).count();
        let kept = &whole.glyphs[..fits];
        self.draw(canvas, at, kept, colour);
        let end = kept.last().map_or(0.0, |glyph| glyph.end).round() as i32;
        self.draw(canvas, (at.0 + end, at.1), &ellipsis.glyphs, colour);
    }
}

/// Letters for the painter's tests, which have no font.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Letters that are plain shapes: a letter is a block in the middle
    /// of its cell, and a name a bar a pixel high just above the line
    /// its letters would stand on, as long as the name's letters are
    /// wide or as its room.
    pub(crate) struct Blocks;

    impl Letters for Blocks {
        fn cell(&mut self, size: f32) -> Cell {
            Cell {
                width: (size * 4.0 / 7.0).round() as i32,
                height: (size * ROW).round() as i32,
                baseline: (size * 1.1).round() as i32,
            }
        }

        fn letter(
            &mut self,
            canvas: &mut Canvas<'_>,
            at: (i32, i32),
            span: i32,
            _text: &str,
            ink: Ink,
        ) {
            let high = self.cell(ink.size).height;
            canvas.fill(Rect::new(at.0 + 2, at.1 + 4, span - 4, high - 8), ink.colour);
        }

        fn name_width(&mut self, text: &str, size: f32) -> i32 {
            text.chars().count() as i32 * self.cell(size).width
        }

        fn name(
            &mut self,
            canvas: &mut Canvas<'_>,
            at: (i32, i32),
            room: i32,
            text: &str,
            size: f32,
            colour: Colour,
        ) {
            let wide = self.name_width(text, size).min(room);
            canvas.fill(Rect::new(at.0, at.1 - 1, wide, 1), colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locale_is_langs_as_bcp_47_writes_it() {
        assert_eq!(locale_of(Some("de_DE.UTF-8")), "de-DE");
        assert_eq!(locale_of(Some("sr_RS@latin")), "sr-RS");
        assert_eq!(locale_of(Some("C.UTF-8")), "en-US");
        assert_eq!(locale_of(Some("POSIX")), "en-US");
        assert_eq!(locale_of(None), "en-US");
    }

    #[test]
    fn a_folder_without_the_typeface_is_an_error_that_names_it() {
        let folder = std::env::temp_dir().join(format!("terminal-fonts-{}", std::process::id()));
        fs::create_dir_all(folder.join("other")).unwrap();
        fs::write(folder.join("other/notes.txt"), "no font").unwrap();
        let error = Fonts::load(&folder).unwrap_err();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("JetBrains Mono"), "{error}");
    }

    /// With the fonts built (`ob ports`), the typeface's cell at the
    /// size the terminal starts with is the one the design names.
    #[test]
    fn the_cell_at_fourteen_pixels_is_eight_by_twenty_one() {
        let built =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../../out/sysroot/system/resources/fonts");
        let Ok(mut fonts) = Fonts::load(Path::new(built)) else {
            return;
        };
        let cell = fonts.cell(14.0);
        assert_eq!((cell.width, cell.height), (8, 21));
        assert!((13..=17).contains(&cell.baseline), "{cell:?}");
    }
}
