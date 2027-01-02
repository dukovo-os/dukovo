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
//! (`/system/resources/fonts` in the image), and for a script that none of
//! them writes, the font of a bundle that brings one, read when words first
//! need it (`font_index::more`). cosmic-text finds the font
//! each piece of the words is in, the theme's family first, and shapes
//! them; swash draws each glyph once at each size, and the drawing is
//! kept. A glyph stands at a quarter of a pixel across and at a whole
//! pixel down, so words are evenly spaced and their lines are sharp.
//! The same files and the same sums give the same bytes wherever they
//! are run, which the boot tests on the host hold windowd to.
//!
//! **A bundle's font never ends the program for good.** One that the code
//! which shapes and draws fails on, or whose letters are as large as a wall,
//! is let go of with the bundles' others, and the words are in the image's
//! fonts until the next start. What ends the program all the same is
//! remembered in a file ([`tried`], [`Fonts::minding`]). The log has a line
//! that begins with `fonts:`.
//!
//! [`Fixed`] is the consoles' letters, eight pixels wide and sixteen
//! high, at whatever size is asked: what the desktop writes in when
//! the theme's family is not installed, and what tests that compare
//! bytes write in, since the fonts are in the image and not in the
//! source tree.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{fs, io};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Command, Fallback, Family, FontSystem, Metrics, Shaping, SwashCache,
    SwashContent, Weight, fontdb,
};
use font_index::more::{More, for_emoji_alone, for_formulas};
use radix_fbcon::Font;
use unicode_script::{Script, UnicodeScript};

use crate::canvas::{Canvas, Colour, Rect};
use crate::theme;

pub mod tried;
use tried::Tried;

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
/// typeface, and one more for a typeface that sorts its files.
const DEPTH: u32 = 3;

/// How many pieces of words are kept shaped before all are let go.
const KEPT_MOST: usize = 512;

/// How far a letter of a bundle's font reaches from where it stands at the
/// most, in sizes of the letters: as far as a font may have it that is
/// installed (`font_index::gather`).
const REACH_MOST: f32 = 64.0;

/// A glyph of shaped words: which drawing, and where its corner is
/// from the left end of the words on the line the letters stand on.
#[derive(Clone, Copy, Debug)]
struct Placed {
    key: CacheKey,
    x: i32,
    y: i32,
}

/// Words, shaped.
#[derive(Debug, Default)]
struct Shaped {
    glyphs: Vec<Placed>,
    width: i32,
}

/// The families tried, in order, for a letter the theme's family
/// lacks, before any other font that has it. The same on every
/// machine, so that the host draws what the desktop does.
#[derive(Clone)]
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

/// What the family of every face of a bundle is called in the database.
const BUNDLES: &str = "a bundle's";

/// What the weights of a bundle's faces and of those for formulas are raised by.
/// Of the fonts that have a letter the one nearest in weight is taken, so any
/// other of the image's comes before the first, and the first before the second.
const AFTER_THE_IMAGES: u16 = 2000;
const AFTER_BUNDLES: u16 = 4000;

/// Adds the font of a bundle in `bytes` to `fonts`, for letters that none of
/// the image's writes. It loses its family's name: one that calls itself what
/// the image's is called, in whatever language, would have the desktop's own
/// words set in it, and its letters may say something else.
pub fn add_unnamed(fonts: &mut fontdb::Database, bytes: Vec<u8>) {
    add_after(fonts, bytes, AFTER_THE_IMAGES, |families| {
        *families = vec![(BUNDLES.into(), fontdb::Language::English_UnitedStates)];
    });
}

/// Adds the font in `bytes` to `fonts` with its weights raised by `raise` and
/// its families as `name` has them.
fn add_after(
    fonts: &mut fontdb::Database,
    bytes: Vec<u8>,
    raise: u16,
    name: impl Fn(&mut Vec<(String, fontdb::Language)>),
) {
    let mut read = fontdb::Database::new();
    read.load_font_data(bytes);
    for face in read.faces() {
        let mut face = face.clone();
        face.weight = Weight(face.weight.0.min(1000) + raise);
        name(&mut face.families);
        fonts.push_face_info(face);
    }
}

/// What [`Fonts`] keeps.
struct Kept {
    system: FontSystem,
    /// The image's fonts alone and the families after the theme's, which the
    /// words go back to where a bundle's font fails.
    image: (fontdb::Database, After),
    /// The fonts of bundles, for the scripts the image's do not write.
    more: More,
    /// Whether the program lived through drawing with them, if that is noted.
    tried: Option<Tried>,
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

/// The fonts of every font file beneath `folder`, no deeper than three
/// directories, in the order of their names. A font for emoji alone is left
/// out (`font_index::more::for_emoji_alone`): nothing here draws its colors.
/// One with letters for formulas is the last that a letter is taken from
/// (`font_index::more::for_formulas`).
///
/// # Errors
///
/// If a folder or a file cannot be read. A file that is no font is left out by
/// the database.
pub fn read_fonts(folder: &Path) -> io::Result<fontdb::Database> {
    let mut fonts = fontdb::Database::new();
    read_folder(folder, DEPTH, [&for_emoji_alone(folder), &for_formulas(folder)], &mut fonts)?;
    Ok(fonts)
}

/// Reads the font files beneath `folder` but those in `left_out`, no deeper
/// than `depth` directories, into `fonts`, where letters are taken from those in
/// `last` after all others.
fn read_folder(
    folder: &Path,
    depth: u32,
    [left_out, last]: [&BTreeSet<PathBuf>; 2],
    fonts: &mut fontdb::Database,
) -> io::Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            if depth > 1 {
                read_folder(&path, depth - 1, [left_out, last], fonts)?;
            }
            continue;
        }
        let font = path.extension().is_some_and(|ext| {
            ["ttf", "otf", "ttc"].iter().any(|known| ext.eq_ignore_ascii_case(known))
        });
        if !font || left_out.contains(&path) {
            continue;
        }
        let bytes = fs::read(&path)?;
        if last.contains(&path) {
            add_after(fonts, bytes, AFTER_BUNDLES, |_| {});
        } else {
            fonts.load_font_data(bytes);
        }
    }
    Ok(())
}

/// The scripts of the letters of `words`, as ISO 15924 tags, each once;
/// what every script shares is of none.
#[must_use]
pub fn scripts(words: &str) -> Vec<[u8; 4]> {
    let mut found = Vec::new();
    for script in words.chars().map(|letter| letter.script()) {
        let shared = matches!(script, Script::Common | Script::Inherited | Script::Unknown);
        let Ok(tag) = script.short_name().as_bytes().try_into() else { continue };
        if !shared && !found.contains(&tag) {
            found.push(tag);
        }
    }
    found
}

/// What words of `family` in `face` are shaped with.
fn attrs(family: &str, face: Face) -> Attrs<'_> {
    Attrs::new().family(Family::Name(family)).weight(Weight(face.weight))
}

impl Fonts {
    /// The fonts beneath the first of `folders`, to write words in the
    /// family `named` gives, and those that the others' indexes list for the
    /// scripts it lacks, as `font_index::folders` orders them.
    ///
    /// # Errors
    ///
    /// If the first folder cannot be read, or holds no face of the family:
    /// the words are then written in [`Fixed`] letters. Another that cannot
    /// be read is left out.
    pub fn load(folders: &[PathBuf], named: &theme::Fonts) -> io::Result<Fonts> {
        let folder = folders.first().map_or(Path::new(font_index::folders::IMAGE), |f| f);
        let mut fonts = read_fonts(folder)?;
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
        let after = After(named.fallback.iter().map(|name| &*name.clone().leak()).collect());
        let locale = locale_of(std::env::var("LANG").ok().as_deref());
        // The files' bytes are shared by the two.
        let image = (fonts.clone(), after.clone());
        Ok(Fonts {
            kept: RefCell::new(Kept {
                system: FontSystem::new_with_locale_and_db_and_fallback(locale, fonts, after),
                image,
                more: More::after_the_first(folders),
                tried: None,
                drawn: SwashCache::new(),
                shaped: HashMap::new(),
                family: family.into(),
                lines: HashMap::new(),
            }),
        })
    }

    /// The same, with `file` to note in that words are begun with the fonts of
    /// the bundles in `folders`, those it was loaded from. If a program
    /// before this one did not live through that, there are none.
    #[must_use]
    pub fn minding(mut self, file: &Path, folders: &[PathBuf]) -> Fonts {
        let kept = self.kept.get_mut();
        let tried = Tried::read(file, folders);
        if tried.is_given_up() {
            eprintln!(
                "fonts: the program ended as it drew with the fonts of installed bundles, so \
                 words are in the image's fonts alone until other bundles are installed or {} is \
                 removed",
                file.display()
            );
            kept.more = More::default();
        }
        kept.tried = Some(tried);
        self
    }

    /// `words` shaped in `face`, with the drawing of each glyph kept if they
    /// are to be `drawn`. Where that fails with a bundle's font, all bundles'
    /// are let go of.
    fn set(&self, face: Face, words: &str, drawn: bool) -> Rc<Shaped> {
        let work = || self.kept.borrow_mut().set(face, words, drawn);
        let why = match catch_unwind(AssertUnwindSafe(work)) {
            Ok(Some(shaped)) => return shaped,
            Ok(None) => None,
            Err(panic) => Some(panic),
        };
        let kept = &mut *self.kept.borrow_mut();
        if !kept.let_go_of_bundles()
            && let Some(panic) = why
        {
            resume_unwind(panic);
        }
        kept.set(face, words, drawn).unwrap_or_default()
    }
}

impl Kept {
    /// What [`Fonts::set`] does, or nothing if a glyph is as large as none is.
    fn set(&mut self, face: Face, words: &str, drawn: bool) -> Option<Rc<Shaped>> {
        let known = self.shaped.get(&(words.into(), face)).map(Rc::clone);
        let has = |glyph: &Placed| self.drawn.image_cache.contains_key(&glyph.key);
        if let Some(shaped) = &known
            && (!drawn || shaped.glyphs.iter().all(has))
        {
            return known;
        }
        // Once a bundle's font is held, any words may have a sign of it.
        let of_bundles = self.more.is_held() || self.more.looks_for(&scripts(words));
        let tried = self.tried.as_ref().filter(|_| of_bundles);
        tried.inspect(|tried| tried.begins());
        let shaped = known.unwrap_or_else(|| self.shape_and_keep(face, words));
        if drawn {
            for glyph in &shaped.glyphs {
                self.draw(glyph.key, of_bundles)?;
            }
        }
        self.tried.as_mut().filter(|_| of_bundles).map(Tried::ends);
        Some(shaped)
    }

    /// Draws the glyph `key`, which may be `of_bundles`, unless it is drawn or
    /// reaches too far.
    fn draw(&mut self, key: CacheKey, of_bundles: bool) -> Option<()> {
        if of_bundles && !self.drawn.image_cache.contains_key(&key) {
            #[cfg(test)]
            tests::fail_if_asked();
            let most = f32::from_bits(key.font_size_bits) * REACH_MOST;
            let outline = self.drawn.get_outline_commands_uncached(&mut self.system, key);
            let ends = outline.iter().flatten().flat_map(|command| match *command {
                Command::MoveTo(to) | Command::LineTo(to) => [to; 3],
                Command::QuadTo(by, to) => [by, to, to],
                Command::CurveTo(by, and, to) => [by, and, to],
                Command::Close => [(0.0, 0.0).into(); 3],
            });
            // One that is no number is too far too.
            if !ends.flat_map(|end| [end.x, end.y]).all(|end| end.abs() <= most) {
                return None;
            }
        }
        self.drawn.get_image(&mut self.system, key);
        Some(())
    }

    /// Goes back to the image's fonts. Returns false if there were no others.
    fn let_go_of_bundles(&mut self) -> bool {
        let had = !std::mem::take(&mut self.more).is_empty();
        if had {
            eprintln!(
                "fonts: a letter of an installed bundle's font cannot be drawn, so words are in \
                 the image's fonts alone until the next start"
            );
            let ((fonts, after), locale) = (self.image.clone(), self.system.locale().to_owned());
            self.system = FontSystem::new_with_locale_and_db_and_fallback(locale, fonts, after);
            self.shaped.clear();
            self.drawn = SwashCache::new();
            // The file stays, and the next start knows.
            self.tried = None;
        }
        had
    }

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

    /// Shapes `words` in `face` as one line, and keeps it.
    fn shape_and_keep(&mut self, face: Face, words: &str) -> Rc<Shaped> {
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
        let scripts = scripts(words);
        let more = self.more.for_text(&scripts, Some(self.system.locale()));
        // Asked for the database, cosmic-text lets go of what it found in it.
        if !more.is_empty() {
            let fonts = self.system.db_mut();
            more.into_iter().for_each(|font| add_unnamed(fonts, font));
        }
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
        self.set(face, words, false).width
    }

    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        face: Face,
        words: &str,
        colour: Colour,
    ) {
        let shaped = self.set(face, words, true);
        let kept = &mut *self.kept.borrow_mut();
        let stands = at.1 + kept.line(face).1;
        for placed in &shaped.glyphs {
            let Some(Some(image)) = kept.drawn.image_cache.get(&placed.key) else { continue };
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
    use std::cell::Cell;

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
        let error = Fonts::load(std::slice::from_ref(&folder), &named).unwrap_err();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("Noto Sans"), "{error}");
    }

    /// A folder with a font of the image's and one with a bundle's, in `at`.
    fn arabic_fonts(at: &Path) -> [PathBuf; 2] {
        let folders = [at.join("image"), at.join("more")];
        let latin = include_bytes!("../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
        let arabic = include_bytes!("../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf");
        for (folder, font) in folders.iter().zip([&latin[..], &arabic[..]]) {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("Letters.ttf"), font).unwrap();
            let index = font_index::Index::scan(folder).unwrap();
            fs::write(folder.join("index"), index.write()).unwrap();
        }
        folders
    }

    /// A title in a script of a bundle's font, drawn with the image's fonts
    /// alone and with that bundle's, whose folder `change` is given first.
    fn arabic_title(name: &str, change: impl Fn(&Path)) -> [Vec<u8>; 2] {
        let at = std::env::temp_dir().join(format!("frame-more-{name}-{}", std::process::id()));
        let [image, more] = arabic_fonts(&at);
        change(&more);
        let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
        let drawn = [vec![image.clone()], vec![image, more.clone()]].map(|folders| {
            let fonts = Fonts::load(&folders, &named).unwrap();
            // A title in the image's scripts reads no more: its file may go.
            let plain = fonts.width(TITLE, "Files");
            assert!(plain > 0);
            let rect = Rect::new(0, 0, 80, 24);
            let mut pixels = vec![0; Canvas::bytes_of(&rect)];
            let mut canvas = Canvas::over(rect, &mut pixels);
            fonts.write(&mut canvas, (0, 0), TITLE, "\u{634}", Colour::WHITE);
            pixels
        });
        fs::remove_dir_all(&at).unwrap();
        drawn
    }

    #[test]
    fn a_title_in_a_script_the_image_lacks_takes_a_bundles_font() {
        let [image, more] = arabic_title("takes", |_| {});
        assert_ne!(image, more);
    }

    thread_local! {
        /// Whether the next glyph of a bundle's font ends what draws it.
        static FAILS: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn fail_if_asked() {
        assert!(!FAILS.take(), "a glyph fails");
    }

    /// Where the table `tag` of `font` is, and its record.
    fn table(font: &[u8], tag: [u8; 4]) -> (usize, usize) {
        let record = 12 + 16 * font[12..].chunks(16).position(|entry| entry[..4] == tag).unwrap();
        let at = u32::from_be_bytes(font[record + 8..record + 12].try_into().unwrap());
        (at.try_into().unwrap(), record)
    }

    #[test]
    fn a_bundles_font_that_cannot_be_drawn_leaves_a_title_in_the_images() {
        let [image, more] = arabic_title("fails", |_| FAILS.set(true));
        assert!(!FAILS.get(), "the bundle's font was tried");
        assert!(image == more);
        // With 16 units to the em, the letter is as wide as four desktops.
        let [image, more] = arabic_title("wall", |more| {
            let file = more.join("Letters.ttf");
            let mut font = fs::read(&file).unwrap();
            let head = table(&font, *b"head").0;
            font[head + 18..head + 20].copy_from_slice(&16_u16.to_be_bytes());
            fs::write(&file, font).unwrap();
        });
        assert!(image == more);
    }

    #[test]
    fn a_bundles_fonts_are_let_go_of_after_two_programs_did_not_live_through_them() {
        let at = std::env::temp_dir().join(format!("frame-tried-{}", std::process::id()));
        let (folders, file) = ([at.join("image"), at.join("more")], at.join("state/tried"));
        fs::create_dir_all(&folders[1]).unwrap();
        fs::write(folders[1].join("index"), b"one").unwrap();
        let read = || Tried::read(&file, &folders);
        for times in 0..2 {
            assert!(!read().is_given_up(), "{times}");
            // The program ends here.
            read().begins();
        }
        assert!(read().is_given_up());
        // Another bundle is installed, and its fonts are drawn.
        fs::write(folders[1].join("index"), b"another").unwrap();
        let mut tried = read();
        assert!(!tried.is_given_up());
        tried.begins();
        assert!(file.exists());
        tried.ends();
        assert!(!file.exists() && !read().is_given_up());
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_title_that_is_drawn_leaves_no_note_and_one_that_is_not_leaves_one() {
        let at = std::env::temp_dir().join(format!("frame-minding-{}", std::process::id()));
        let folders = arabic_fonts(&at);
        let file = at.join("tried");
        let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
        let load = || Fonts::load(&folders, &named).unwrap().minding(&file, &folders);
        for fails in [false, true, true] {
            let fonts = load();
            assert!(!fonts.kept.borrow().more.is_empty());
            FAILS.set(fails);
            fonts.set(TITLE, "\u{634}", true);
            assert_eq!(file.exists(), fails);
        }
        assert!(load().kept.borrow().more.is_empty());
        fs::remove_dir_all(&at).unwrap();
    }

    /// The sign-in screen says "Password" in the image's letters, whatever a
    /// bundle calls its own.
    #[test]
    fn a_bundles_font_that_is_called_what_the_images_is_sets_none_of_its_words() {
        let at = std::env::temp_dir().join(format!("frame-named-{}", std::process::id()));
        let folders = arabic_fonts(&at);
        let file = folders[1].join("Letters.ttf");
        let mut font = fs::read(&file).unwrap();
        // The family "Own" in English and "Noto Sans" in German, and the face's
        // PostScript name. It is bold, which the image has no face for.
        let names = [(1, 0x409, "Own"), (1, 0x407, "Noto Sans"), (6, 0x409, "Own")];
        let texts = names.map(|(.., name)| -> Vec<u8> {
            name.encode_utf16().flat_map(u16::to_be_bytes).collect()
        });
        let mut table_of_names = [0_u16, 3, 6 + 3 * 12].map(u16::to_be_bytes).concat();
        let mut start = 0;
        for ((number, language, _), text) in names.iter().zip(&texts) {
            let length = u16::try_from(text.len()).unwrap();
            let record = [3, 1, *language, *number, length, start];
            table_of_names.extend(record.map(u16::to_be_bytes).concat());
            start += length;
        }
        table_of_names.extend(texts.concat());
        let weight = table(&font, *b"OS/2").0 + 4;
        font[weight..weight + 2].copy_from_slice(&700_u16.to_be_bytes());
        let record = table(&font, *b"name").1;
        let place = [font.len(), table_of_names.len()].map(|n| u32::try_from(n).unwrap());
        font[record + 8..record + 16].copy_from_slice(&place.map(u32::to_be_bytes).concat());
        font.extend(table_of_names);
        fs::write(&file, font).unwrap();
        let index = font_index::Index::scan(&folders[1]).unwrap();
        assert_eq!(index.faces()[0].family, "Own");
        fs::write(folders[1].join("index"), index.write()).unwrap();
        let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
        let fonts = Fonts::load(&folders, &named).unwrap();
        let bold = Face::of(150, 700);
        let font_of = |words: &str| fonts.set(bold, words, false).glyphs[0].key.font_id;
        let (image, bundle) = (font_of("12"), font_of("\u{634}"));
        assert_ne!(image, bundle);
        assert_eq!(font_of("34"), image);
        fs::remove_dir_all(&at).unwrap();
    }

    /// The image's face for mathematics has Arabic letters that never join.
    #[test]
    fn a_title_takes_a_bundles_letters_before_those_for_formulas() {
        let at = std::env::temp_dir().join(format!("frame-formulas-{}", std::process::id()));
        let folders = arabic_fonts(&at);
        fs::copy(folders[1].join("Letters.ttf"), folders[0].join("Math.ttf")).unwrap();
        let mut faces = font_index::Index::scan(&folders[0]).unwrap().faces().to_vec();
        for face in faces.iter_mut().filter(|face| face.family != "Noto Sans") {
            face.family = "Math".into();
            face.scripts.push(font_index::SYMBOLS);
        }
        fs::write(folders[0].join("index"), font_index::Index::new(faces).write()).unwrap();
        let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
        let family_of = |folders: &[PathBuf]| {
            let fonts = Fonts::load(folders, &named).unwrap();
            let id = fonts.set(TITLE, "\u{634}", false).glyphs[0].key.font_id;
            let kept = fonts.kept.borrow();
            kept.system.db().face(id).unwrap().families[0].0.clone()
        };
        assert_eq!(family_of(&folders), BUNDLES);
        assert_eq!(family_of(&folders[..1]), "Noto Sans Arabic");
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_bundles_font_that_is_gone_or_damaged_changes_no_title() {
        let gone = |more: &Path| fs::remove_dir_all(more).unwrap();
        let cut = |more: &Path| fs::write(more.join("Letters.ttf"), b"\0\x01\0\0").unwrap();
        let unlisted = |more: &Path| fs::write(more.join("index"), b"DKFONTIX").unwrap();
        for (name, change) in
            [("gone", &gone as &dyn Fn(&Path)), ("cut", &cut), ("unlisted", &unlisted)]
        {
            let [image, more] = arabic_title(name, change);
            assert_eq!(image, more, "{name}");
        }
    }

    /// A name with an emoji is never drawn as the name without it, which
    /// another person may have.
    #[test]
    fn a_name_with_an_emoji_shows_a_box_for_it_with_and_without_the_emoji_font() {
        let folder = std::env::temp_dir().join(format!("frame-emoji-{}", std::process::id()));
        fs::create_dir_all(folder.join("emoji")).unwrap();
        let latin = include_bytes!("../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
        let emoji = include_bytes!("../../dukui/dukui-text/testdata/NotoColorEmoji-Subset.ttf");
        fs::write(folder.join("Letters.ttf"), latin).unwrap();
        fs::write(folder.join("emoji/Emoji.ttf"), emoji).unwrap();
        let index = font_index::Index::scan(&folder).unwrap();
        fs::write(folder.join("index"), index.write()).unwrap();
        let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
        let drawn = |fonts: &Fonts, words: &str| {
            let rect = Rect::new(0, 0, 80, 24);
            let mut pixels = vec![0; Canvas::bytes_of(&rect)];
            let mut canvas = Canvas::over(rect, &mut pixels);
            fonts.write(&mut canvas, (0, 0), TITLE, words, Colour::WHITE);
            pixels
        };
        let with = Fonts::load(std::slice::from_ref(&folder), &named).unwrap();
        fs::remove_file(folder.join("emoji/Emoji.ttf")).unwrap();
        let without = Fonts::load(std::slice::from_ref(&folder), &named).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert_ne!(drawn(&with, "Ada \u{1F600}"), drawn(&with, "Ada "));
        assert_eq!(drawn(&with, "Ada \u{1F600}"), drawn(&without, "Ada \u{1F600}"));
    }

    #[test]
    fn the_scripts_of_a_title_are_its_letters_each_once() {
        assert_eq!(scripts("Hello, \u{645}\u{631} 12 world"), [*b"Latn", *b"Arab"]);
        assert!(scripts("12 \u{301} !").is_empty());
    }

    /// With the fonts built (`ob ports`), a title's line is as the
    /// design has it, and heavier words are wider.
    #[test]
    fn the_built_fonts_give_a_title_its_line() {
        let built =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../../out/sysroot/system/resources/fonts");
        let named = theme::Source::built_in().fonts();
        let Ok(fonts) = Fonts::load(&[built.into()], &named) else {
            return;
        };
        assert_eq!(fonts.rows(TITLE), 21);
        let plain = fonts.width(TITLE, "Administrator");
        assert!((85..=105).contains(&plain), "{plain}");
        assert!(fonts.width(Face::of(150, 600), "Administrator") > plain);
        assert_eq!(fonts.cut(), "…");
    }
}
