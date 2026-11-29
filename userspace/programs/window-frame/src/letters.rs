// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The letters windowd's words are written in (ADR 0873).
//!
//! [`Letters`] is what the frame, the panels, the banners and the tips
//! ask of whatever writes their words: how many rows a line takes, how
//! wide some words are, and the words themselves on a canvas. There
//! are two that answer.
//!
//! [`Fonts`] is the desktop's fonts, the files beneath a directory
//! (`/system/resources/fonts` in the image). cosmic-text finds the font
//! each piece of the words is in, the theme's family first, and shapes
//! them; swash draws each glyph once at each size, and the drawing is
//! kept. A glyph stands at a quarter of a pixel across and at a whole
//! pixel down, so words are evenly spaced and their lines are sharp.
//! The same files and the same sums give the same bytes wherever they
//! are run, which the boot tests on the host hold windowd to.
//!
//! [`Fixed`] is the consoles' letters, eight pixels wide and sixteen
//! high, at whatever size is asked: what the desktop writes in when
//! the theme's family is not installed, and what tests that compare
//! bytes write in, since the fonts are in the image and not in the
//! source tree.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::{fs, io};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Fallback, Family, FontSystem, Metrics, Shaping, SwashCache,
    SwashContent, Weight, fontdb,
};
use radix_fbcon::Font;
use unicode_script::Script;

use crate::canvas::{Canvas, Colour, Rect};
use crate::theme;

/// How some words are set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    /// The size of the letters, in 10ths of a pixel.
    pub size: i32,
    /// How heavy they are, where 400 is plain and 700 bold.
    pub weight: u16,
}

impl Face {
    /// The weight of plain letters.
    pub const PLAIN: u16 = 400;

    /// The weight from which [`Fixed`] writes letters twice, a column
    /// apart.
    pub const HEAVY: u16 = 600;

    /// Plain letters of `size` 10ths of a pixel.
    pub const fn plain(size: i32) -> Face {
        Face { size, weight: Face::PLAIN }
    }

    /// Letters of `size` 10ths of a pixel and of `weight`.
    pub const fn of(size: i32, weight: u16) -> Face {
        Face { size, weight }
    }
}

/// What writes windowd's words.
pub trait Letters: std::fmt::Debug {
    /// How many rows a line of words in `face` takes.
    fn rows(&self, face: Face) -> i32;

    /// How wide `words` are in `face`.
    fn width(&self, face: Face, words: &str) -> i32;

    /// Writes `words` in `face` and `colour`, the top left corner of
    /// their line at `at`.
    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        face: Face,
        words: &str,
        colour: Colour,
    );

    /// What stands at the end of words that were cut.
    fn cut(&self) -> &'static str;
}

/// The row at which words in `face` are written to stand in the middle
/// of the rows from `top` for `rows`.
pub fn middle(letters: &dyn Letters, face: Face, top: i32, rows: i32) -> i32 {
    top + (rows - letters.rows(face)) / 2
}

/// `words` as they fit in `room` columns in `face`: all of them, or as
/// many of their first letters as leave room for [`Letters::cut`] after
/// them. `None` if not even that fits.
pub fn fitted<'a>(
    letters: &dyn Letters,
    face: Face,
    room: i32,
    words: &'a str,
) -> Option<std::borrow::Cow<'a, str>> {
    if letters.width(face, words) <= room {
        return Some(words.into());
    }
    let cut = letters.cut();
    let ends: Vec<usize> = words.char_indices().map(|(at, _)| at).collect();
    let shown = |count: usize| {
        let text = format!("{}{cut}", &words[..ends[count]]);
        (letters.width(face, &text) <= room).then_some(text)
    };
    // The most letters that fit: fewer letters are never wider.
    let (mut fits, mut over) = (0, ends.len());
    while over - fits > 1 {
        let half = fits + (over - fits) / 2;
        if shown(half).is_some() {
            fits = half;
        } else {
            over = half;
        }
    }
    // Words cut to nothing but the mark say nothing.
    if fits == 0 { None } else { shown(fits).map(Into::into) }
}

/// Writes `words` from `at` in `face`, in no more than `room` columns:
/// words that are wider are cut ([`fitted`]). `under` is a copy that
/// sets the words off: how many rows lower it is written, and its
/// colour.
#[allow(clippy::too_many_arguments, reason = "what is written, where, and how it looks")]
pub fn words(
    canvas: &mut Canvas<'_>,
    letters: &dyn Letters,
    at: (i32, i32),
    room: i32,
    face: Face,
    words: &str,
    colour: Colour,
    under: Option<(i32, Colour)>,
) {
    let Some(shown) = fitted(letters, face, room, words) else { return };
    if let Some((lower, under)) = under {
        letters.write(canvas, (at.0, at.1 + lower), face, &shown, under);
    }
    letters.write(canvas, at, face, &shown, colour);
}

/// The consoles' font the fixed letters are.
const FIXED: &str = "8x16";

/// The consoles' letters, the same at every size. Heavy words are
/// written twice, a column apart, and so reach a column past what they
/// measure.
#[derive(Debug)]
pub struct Fixed {
    font: Option<Font<'static>>,
}

impl Fixed {
    /// The consoles' letters. Without the consoles' font, which every
    /// build has, they measure nothing and write nothing.
    pub fn new() -> Fixed {
        Fixed { font: radix_fbcon::builtin_font(FIXED) }
    }
}

impl Default for Fixed {
    fn default() -> Fixed {
        Fixed::new()
    }
}

impl Letters for Fixed {
    fn rows(&self, _face: Face) -> i32 {
        self.font.as_ref().map_or(0, |font| font.height as i32)
    }

    fn width(&self, _face: Face, words: &str) -> i32 {
        self.font.as_ref().map_or(0, |font| words.chars().count() as i32 * font.width as i32)
    }

    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        face: Face,
        words: &str,
        colour: Colour,
    ) {
        let Some(font) = &self.font else { return };
        canvas.text(font, at, words, colour);
        if face.weight >= Face::HEAVY {
            canvas.text(font, (at.0 + 1, at.1), words, colour);
        }
    }

    fn cut(&self) -> &'static str {
        "..."
    }
}

/// How deep the directories of fonts are read: a directory for each
/// typeface, and its files.
const DEPTH: u32 = 2;

/// How many pieces of words are kept shaped before all are let go.
const KEPT_MOST: usize = 512;

/// A glyph of shaped words: which drawing, and where its corner is
/// from the left end of the words on the line the letters stand on.
#[derive(Clone, Copy, Debug)]
struct Placed {
    key: CacheKey,
    x: i32,
    y: i32,
}

/// Words, shaped.
#[derive(Debug)]
struct Shaped {
    glyphs: Vec<Placed>,
    width: i32,
}

/// The families tried, in order, for a letter the theme's family
/// lacks, before any other font that has it. The same on every
/// machine, so that the host draws what the desktop does.
struct After(Vec<&'static str>);

impl Fallback for After {
    fn common_fallback(&self) -> &[&'static str] {
        &self.0
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn script_fallback(&self, _script: Script, _locale: &str) -> &[&'static str] {
        &[]
    }
}

/// The desktop's fonts and what has been drawn from them. What is
/// kept changes as words are asked for, which asks nothing of whoever
/// asks.
pub struct Fonts {
    kept: RefCell<Kept>,
}

/// What [`Fonts`] keeps.
struct Kept {
    system: FontSystem,
    drawn: SwashCache,
    shaped: HashMap<(Box<str>, Face), Rc<Shaped>>,
    /// The family the words are set in.
    family: Box<str>,
    /// The rows a line takes and the row its letters stand on, by the
    /// face.
    lines: HashMap<Face, (i32, i32)>,
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let family = self.kept.try_borrow().map_or_default(|kept| kept.family.clone());
        f.debug_struct("Fonts").field("family", &family).finish_non_exhaustive()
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
/// directories, into `fonts`, in the order of their names. A file that
/// cannot be read is an error; one that is no font is left out by the
/// database.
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

/// What words of `family` in `face` are shaped with.
fn attrs(family: &str, face: Face) -> Attrs<'_> {
    Attrs::new().family(Family::Name(family)).weight(Weight(face.weight))
}

impl Fonts {
    /// The fonts beneath `folder`, to write words in the family
    /// `named` gives.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read, or holds no face of the family:
    /// the words are then written in [`Fixed`] letters.
    pub fn load(folder: &Path, named: &theme::Fonts) -> io::Result<Fonts> {
        let mut fonts = fontdb::Database::new();
        read_fonts(folder, DEPTH, &mut fonts)?;
        let family = named.family.as_str();
        let found = fonts.faces().any(|face| face.families.iter().any(|(name, _)| name == family));
        if !found {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no {family} font in {}", folder.display()),
            ));
        }
        fonts.set_sans_serif_family(family);
        // The names live as long as the fonts are asked for letters,
        // which is as long as the desktop runs: the fonts are read when
        // it starts and when its theme names other families.
        let after = named.fallback.iter().map(|name| &*name.clone().leak()).collect();
        let locale = locale_of(std::env::var("LANG").ok().as_deref());
        Ok(Fonts {
            kept: RefCell::new(Kept {
                system: FontSystem::new_with_locale_and_db_and_fallback(
                    locale,
                    fonts,
                    After(after),
                ),
                drawn: SwashCache::new(),
                shaped: HashMap::new(),
                family: family.into(),
                lines: HashMap::new(),
            }),
        })
    }
}

impl Kept {
    /// The letters' size in pixels.
    fn size(face: Face) -> f32 {
        face.size.max(10) as f32 / 10.0
    }

    /// The rows a line in `face` takes, and the row of them its letters
    /// stand on: by the theme's family alone, so that a letter of
    /// another font moves no line.
    fn line(&mut self, face: Face) -> (i32, i32) {
        if let Some(line) = self.lines.get(&face) {
            return *line;
        }
        let size = Kept::size(face);
        let weight = Weight(face.weight);
        let asked = fontdb::Query {
            families: &[Family::Name(&self.family)],
            weight,
            ..fontdb::Query::default()
        };
        let first = self.system.db().query(&asked);
        let font = first.and_then(|id| self.system.get_font(id, weight));
        // Above and below the line the letters stand on, in pixels.
        let (above, below) = font.map_or((size, 0.0), |font| {
            let sizes = font.metrics();
            let scale = size / f32::from(sizes.units_per_em.max(1));
            (sizes.ascent * scale, -sizes.descent * scale)
        });
        let rows = (above + below).ceil();
        let line = (rows as i32, ((rows - above - below) / 2.0 + above).round() as i32);
        self.lines.insert(face, line);
        line
    }

    /// `words` shaped in `face`, as one line.
    fn shaped(&mut self, face: Face, words: &str) -> Rc<Shaped> {
        if let Some(shaped) = self.shaped.get(&(words.into(), face)) {
            return Rc::clone(shaped);
        }
        if self.shaped.len() >= KEPT_MOST {
            self.shaped.clear();
            self.drawn.image_cache.clear();
        }
        let shaped = Rc::new(self.shape(face, words));
        self.shaped.insert((words.into(), face), Rc::clone(&shaped));
        shaped
    }

    /// Shapes `words` in `face` as one line.
    fn shape(&mut self, face: Face, words: &str) -> Shaped {
        let size = Kept::size(face);
        let attrs = attrs(&self.family, face);
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, size));
        buffer.set_size(None, None);
        buffer.set_text(words, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        let mut shaped = Shaped { glyphs: Vec::new(), width: 0 };
        // One line: nothing wraps the words, and what would end a line
        // in them is not written.
        if let Some(run) = buffer.layout_runs().next() {
            shaped.width = run.line_w.ceil() as i32;
            for glyph in run.glyphs {
                let placed = glyph.physical((0.0, 0.0), 1.0);
                shaped.glyphs.push(Placed { key: placed.cache_key, x: placed.x, y: placed.y });
            }
        }
        shaped
    }
}

impl Letters for Fonts {
    fn rows(&self, face: Face) -> i32 {
        self.kept.borrow_mut().line(face).0
    }

    fn width(&self, face: Face, words: &str) -> i32 {
        self.kept.borrow_mut().shaped(face, words).width
    }

    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        face: Face,
        words: &str,
        colour: Colour,
    ) {
        let kept = &mut *self.kept.borrow_mut();
        let stands = at.1 + kept.line(face).1;
        let shaped = kept.shaped(face, words);
        for placed in &shaped.glyphs {
            let Some(image) = kept.drawn.get_image(&mut kept.system, placed.key) else {
                continue;
            };
            let rect = Rect::new(
                at.0 + placed.x + image.placement.left,
                stands + placed.y - image.placement.top,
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

    fn cut(&self) -> &'static str {
        "\u{2026}"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: Face = Face::plain(150);

    #[test]
    fn fixed_letters_are_eight_wide_and_sixteen_high_at_every_size() {
        let fixed = Fixed::new();
        for face in [TITLE, Face::plain(120), Face::of(145, 600)] {
            assert_eq!(fixed.rows(face), 16);
            assert_eq!(fixed.width(face, "Files"), 40);
        }
        assert_eq!(middle(&fixed, TITLE, 4, 30), 11);
    }

    #[test]
    fn heavy_fixed_letters_are_written_twice_a_column_apart() {
        let rect = Rect::new(0, 0, 20, 16);
        let drawn = |face: Face| {
            let mut pixels = vec![0; Canvas::bytes_of(&rect)];
            Fixed::new().write(&mut Canvas::over(rect, &mut pixels), (0, 0), face, "I", TITLE_INK);
            let lit = |x: i32| (0..16).any(|y| pixels[((y * 20 + x) * 4 + 3) as usize] != 0);
            (0..20).filter(|x| lit(*x)).collect::<Vec<_>>()
        };
        const TITLE_INK: Colour = Colour::WHITE;
        let plain = drawn(TITLE);
        let heavy = drawn(Face::of(150, 600));
        assert!(!plain.is_empty());
        assert_eq!(heavy.first(), plain.first());
        assert_eq!(heavy.last().copied(), plain.last().map(|x| x + 1));
    }

    #[test]
    fn words_wider_than_their_room_end_in_the_cut() {
        let fixed = Fixed::new();
        let fits = |room: i32, words: &str| {
            fitted(&fixed, TITLE, room, words).map(std::borrow::Cow::into_owned)
        };
        assert_eq!(fits(80, "Files").as_deref(), Some("Files"));
        assert_eq!(fits(40, "Files").as_deref(), Some("Files"));
        // Five letters' room: two and the three dots.
        assert_eq!(fits(40, "Settings").as_deref(), Some("Se..."));
        assert_eq!(fits(47, "Settings").as_deref(), Some("Se..."));
        assert_eq!(fits(48, "Settings").as_deref(), Some("Set..."));
        // A letter is not cut in two, whatever it is made of.
        assert_eq!(fits(40, "Żółć jeża").as_deref(), Some("Żó..."));
        // No room for a letter and the dots: nothing.
        assert_eq!(fits(31, "Settings"), None);
        assert_eq!(fits(0, "Settings"), None);
        assert_eq!(fits(0, "").as_deref(), Some(""));
    }

    #[test]
    fn a_locale_is_written_as_fonts_are_chosen_by() {
        assert_eq!(locale_of(Some("de_DE.UTF-8")), "de-DE");
        assert_eq!(locale_of(Some("sr_RS@latin")), "sr-RS");
        assert_eq!(locale_of(Some("C")), "en-US");
        assert_eq!(locale_of(None), "en-US");
    }

    #[test]
    fn a_folder_without_the_family_is_an_error_that_names_it() {
        let folder = std::env::temp_dir().join(format!("frame-fonts-{}", std::process::id()));
        fs::create_dir_all(folder.join("other")).unwrap();
        fs::write(folder.join("other/notes.txt"), "no font").unwrap();
        let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
        let error = Fonts::load(&folder, &named).unwrap_err();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("Noto Sans"), "{error}");
    }

    /// With the fonts built (`ob ports`), a title's line is as the
    /// design has it, and heavier words are wider.
    #[test]
    fn the_built_fonts_give_a_title_its_line() {
        let built =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../../out/sysroot/system/resources/fonts");
        let named = theme::Source::built_in().fonts();
        let Ok(fonts) = Fonts::load(Path::new(built), &named) else {
            return;
        };
        assert_eq!(fonts.rows(TITLE), 21);
        let plain = fonts.width(TITLE, "Administrator");
        assert!((85..=105).contains(&plain), "{plain}");
        assert!(fonts.width(Face::of(150, 600), "Administrator") > plain);
        assert_eq!(fonts.cut(), "…");
    }
}
