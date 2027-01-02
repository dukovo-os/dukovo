// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text on the CPU (section 36.2): fonts, glyph runs, and the cache of
//! each glyph's coverage.
//!
//! A glyph is rasterized once for its font, size, variation, subpixel
//! position and kind of anti-aliasing, from its outline with light
//! hinting, by the same pipeline that fills paths, and kept in a bounded
//! cache that every thread drawing tiles shares: the first thread that
//! needs a glyph rasterizes it, and the others wait for it rather than
//! draw it twice. A run is painted a whole tile at a time from that
//! coverage, in its color, in the scene's order (`tiles`).
//!
//! A glyph the font paints in color (COLR, version 0 or 1) is kept as
//! the pixels of a strike instead: premultiplied RGBA, drawn by the same
//! pipeline from the font's own paint graph (`strike`) at the glyph's size
//! and quarter-pixel phase, and composed untinted. Its entry weighs its
//! four bytes a pixel against the same budget and is evicted like any
//! other. A strike is keyed by the text's color only where its paint graph
//! uses it. A glyph with no color layers, or whose graph skrifa refuses,
//! is cached as coverage, as before.
//!
//! LCD text covers each of a pixel's three stripes on its own: the glyph
//! is rasterized at three times the resolution across the stripes and
//! passed through FreeType's default LCD filter, in integers, so it is
//! the same on every processor.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::vec::Vec;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{
    DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target,
};
use skrifa::raw::TableProvider as _;
use skrifa::raw::types::F2Dot14;
use skrifa::{FontRef, GlyphId, MetadataProvider as _};
use vello_common::color::{AlphaColor, Srgb};
use vello_common::fearless_simd::Level;
use vello_common::kurbo::{Affine, BezPath, Point};
use vello_common::paint::PaintType;
use vello_common::pixmap::Pixmap;
use vello_cpu::{RenderContext, RenderSettings, Resources};

use crate::paper::{Letters, Spelled};
use crate::scene::Bounds;
use crate::tuning::tuned;

mod strike;

/// How many MiB of coverage the cache keeps at scale 1; at scale `s` it keeps
/// `s²` times as many, since each glyph has that many more pixels.
const MIB_AT_SCALE_1: u64 = 8;

/// The scale past which the cache's budget grows no more.
const LARGEST_SCALE: f32 = 4.0;

/// Hinting instances kept, the least recently used dropped past it: each
/// holds a font's hinting state for one size and variation.
const HINTING_KEPT: usize = 32;

/// The largest side of a glyph's coverage, in device pixels: a glyph
/// larger than four ems plus a little, or than this, comes only from a
/// broken font or one whose hinting throws a point far away, and is not
/// drawn rather than cost its pixels' memory.
const LARGEST_SIDE: f64 = 1024.0;

/// The largest side of a color glyph's strike, in device pixels. A paint
/// graph fills once for each of its nodes, and a strike costs four bytes a
/// pixel, so it is held below the side of coverage.
const COLOR_LARGEST_SIDE: f64 = 512.0;

/// The cache's shards, each with its own lock, so threads drawing tiles
/// rarely wait for one another.
const SHARDS: usize = 16;

/// The size of the contexts glyphs are rasterized in; a larger glyph gets
/// a context of its own.
const RASTER: u16 = 256;

/// How far the letters of a slanted font lean to the right for each pixel
/// they are high: 12 degrees, as the italics of the interface's font do.
const LEAN: f64 = 0.2126;

/// FreeType's default LCD filter: a five-tap filter over the stripes,
/// summing to 256, which keeps color fringes faint.
const LCD_FILTER: [u32; 5] = [8, 77, 86, 77, 8];

/// A font: its data, and which face in it.
#[derive(Clone)]
pub struct Font {
    inner: Arc<FontInner>,
}

struct FontInner {
    /// Unique among the fonts of a process, for the cache's key.
    id: u64,
    data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    index: u32,
    units_per_em: u16,
    /// The box every glyph of the face fits in, in font units, y up.
    bounds: [i16; 4],
    /// Whether the face has a `COLR` table, so that a glyph may paint in color.
    has_colr: bool,
    /// Whether its letters lean, which the face has not drawn so.
    slanted: bool,
    /// What each glyph asked about so far paints as: the paint graph is
    /// walked once for a glyph, not at every placement.
    paints: RwLock<HashMap<u32, Paint>>,
    /// Paint graphs walked, for the tests that check a glyph is asked once.
    #[cfg(test)]
    walks: AtomicU64,
}

/// How a glyph of a font is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    /// From its outline, as coverage in the text's color.
    Outline,
    /// From its `COLR` paint graph, as a strike; `foreground` where the
    /// graph uses the text's color (palette entry 0xFFFF), so the strike
    /// depends on it.
    Color { foreground: bool },
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("id", &self.inner.id)
            .field("index", &self.inner.index)
            .finish()
    }
}

impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        self.inner.id == other.inner.id
    }
}

impl Eq for Font {}

/// Font data that holds no font at the index given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontError;

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the data holds no font at that index")
    }
}

impl std::error::Error for FontError {}

impl Font {
    /// The face at `index` of the font file or collection in `data`.
    ///
    /// # Errors
    ///
    /// [`FontError`] where `data` holds no face at `index`.
    pub fn new(data: Arc<dyn AsRef<[u8]> + Send + Sync>, index: u32) -> Result<Self, FontError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let face = FontRef::from_index((*data).as_ref(), index).map_err(|_| FontError)?;
        let head = face.head().map_err(|_| FontError)?;
        let units_per_em = head.units_per_em();
        if units_per_em == 0 {
            return Err(FontError);
        }
        let bounds = [head.x_min(), head.y_min(), head.x_max(), head.y_max()];
        let has_colr = face.colr().is_ok();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            inner: Arc::new(FontInner {
                id,
                data,
                index,
                units_per_em,
                bounds,
                has_colr,
                slanted: false,
                paints: RwLock::default(),
                #[cfg(test)]
                walks: AtomicU64::new(0),
            }),
        })
    }

    /// The same face with its letters leaning to the right, which stand for
    /// the italics of a family that has none. It is a font of its own.
    ///
    /// # Panics
    ///
    /// Never: the face was read once.
    #[must_use]
    pub fn slanted(&self) -> Font {
        let mut font = Font::new(Arc::clone(&self.inner.data), self.inner.index)
            .expect("the face was read when the upright font was made");
        if let Some(inner) = Arc::get_mut(&mut font.inner) {
            inner.slanted = true;
        }
        font
    }

    /// `outline`, with y down, as the font draws it.
    fn leaned(&self, mut outline: BezPath) -> BezPath {
        if self.inner.slanted {
            outline.apply_affine(Affine::new([1.0, 0.0, -LEAN, 1.0, 0.0, 0.0]));
        }
        outline
    }

    /// The file it is in, and which face of it, for a page that holds the
    /// glyphs it draws.
    #[must_use]
    pub fn file(&self) -> (Arc<dyn AsRef<[u8]> + Send + Sync>, u32) {
        (Arc::clone(&self.inner.data), self.inner.index)
    }

    /// A number no other font of the process has.
    #[must_use]
    pub fn number(&self) -> u64 {
        self.inner.id
    }

    /// Whether it has a glyph for `character`.
    #[must_use]
    pub fn has(&self, character: char) -> bool {
        self.face().charmap().map(character).is_some_and(|glyph| glyph != GlyphId::NOTDEF)
    }

    /// Whether `glyph` is painted in colors of its own.
    pub(crate) fn in_colors(&self, glyph: u32) -> bool {
        matches!(self.paint(glyph), Paint::Color { .. })
    }

    /// The face, which `new` checked parses.
    fn face(&self) -> FontRef<'_> {
        FontRef::from_index((*self.inner.data).as_ref(), self.inner.index)
            .expect("a font's face parsed when it was made")
    }

    /// How `glyph` is drawn: in color where the face has color layers or a
    /// paint graph skrifa can walk for it, else from its outline. The
    /// answer is kept per glyph, so a glyph's table is parsed once.
    fn paint(&self, glyph: u32) -> Paint {
        if !self.inner.has_colr {
            return Paint::Outline;
        }
        let kept = self.inner.paints.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(&paint) = kept.get(&glyph) {
            return paint;
        }
        drop(kept);
        #[cfg(test)]
        self.inner.walks.fetch_add(1, Ordering::Relaxed);
        let paint = match strike::foreground_use(&self.face(), glyph) {
            Some(foreground) => Paint::Color { foreground },
            None => Paint::Outline,
        };
        self.inner.paints.write().unwrap_or_else(PoisonError::into_inner).insert(glyph, paint);
        paint
    }

    /// The box a glyph is drawn in at `size` pixels an em, around the
    /// glyph's origin, in device pixels with y down: left, top, right,
    /// bottom. It is the face's box, which describes only the default
    /// variation and which a broken font may leave empty, joined with an
    /// em square from the baseline up, and grown by a quarter of an em
    /// for heavier or wider variations and for hinting. Coverage outside
    /// it is not drawn, so every tile agrees on what a run covers.
    fn extent(&self, size: f32) -> [f32; 4] {
        let em = f32::from(self.inner.units_per_em);
        let [x_min, y_min, x_max, y_max] = self.inner.bounds.map(f32::from);
        let (x_min, y_min) = (x_min.min(0.0), y_min.min(-0.25 * em));
        let (x_max, y_max) = (x_max.max(em), y_max.max(em));
        let (scale, margin) = (size / em, 0.25 * size);
        [
            x_min * scale - margin,
            -y_max * scale - margin,
            x_max * scale + margin,
            -y_min * scale + margin,
        ]
    }
}

/// The order of a display's stripes, for LCD text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Subpixel {
    /// Red, green and blue, left to right.
    HorizontalRgb,
    /// Blue, green and red, left to right.
    HorizontalBgr,
    /// Red, green and blue, top to bottom.
    VerticalRgb,
    /// Blue, green and red, top to bottom.
    VerticalBgr,
}

impl Subpixel {
    fn vertical(self) -> bool {
        matches!(self, Self::VerticalRgb | Self::VerticalBgr)
    }

    fn reversed(self) -> bool {
        matches!(self, Self::HorizontalBgr | Self::VerticalBgr)
    }
}

/// How text's edges are smoothed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Antialias {
    /// In gray: the same under any rotation, scale or motion.
    #[default]
    Gray,
    /// Each of a pixel's stripes on its own, for a display whose stripes
    /// are in this order. Drawn only where it can be right (section 36.2);
    /// elsewhere text is gray.
    Lcd(Subpixel),
}

/// A glyph of a run: its ID in the font, and its origin on the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// The glyph's ID in its font.
    pub id: u32,
    /// Its origin's horizontal place.
    pub x: f32,
    /// Its baseline's vertical place.
    pub y: f32,
}

/// Glyphs of one font at one size, placed by the text layout.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub(crate) font: Font,
    pub(crate) size: f32,
    pub(crate) coords: Arc<[i16]>,
    pub(crate) glyphs: Vec<Glyph>,
    pub(crate) one_position: bool,
    pub(crate) letters: Option<Box<Letters>>,
}

impl GlyphRun {
    /// `glyphs` of `font` at `size` pixels an em, at the font's default
    /// variation.
    #[must_use]
    pub fn new(font: Font, size: f32, glyphs: Vec<Glyph>) -> Self {
        Self { font, size, coords: Arc::from([]), glyphs, one_position: false, letters: None }
    }

    /// At the variation whose normalized coordinates, as F2Dot14 bits, are
    /// `coords`, one for each of the font's axes.
    #[must_use]
    pub fn with_coords(mut self, coords: impl Into<Arc<[i16]>>) -> Self {
        self.coords = coords.into();
        self
    }

    /// The text the glyphs are of, and the bytes of it that each stands for,
    /// which a page keeps ([`Painter::for_paper`]): glyphs that are one
    /// letter together have the same.
    ///
    /// [`Painter::for_paper`]: crate::painter::Painter::for_paper
    #[must_use]
    pub fn standing_for(mut self, text: Arc<str>, of: impl Into<Arc<[Range<usize>]>>) -> Self {
        self.letters = Some(Box::new(Letters { text, of: of.into() }));
        self
    }

    /// Glyphs placed on whole pixels across, as runs in Chinese, Japanese
    /// and Korean and in monospace fonts are, where placing glyphs between
    /// pixels gains little: each glyph is then cached once, not up to four
    /// times.
    #[must_use]
    pub fn on_whole_pixels(mut self) -> Self {
        self.one_position = true;
        self
    }

    /// The run cut where `key` changes from one glyph to the next: each
    /// piece with the key of its glyphs, in the run's order.
    #[must_use]
    pub fn cut_by<K: PartialEq>(&self, key: impl Fn(&Glyph) -> K) -> Vec<(K, GlyphRun)> {
        let mut pieces: Vec<(K, Range<usize>)> = Vec::new();
        for (at, glyph) in self.glyphs.iter().enumerate() {
            let its = key(glyph);
            match pieces.last_mut() {
                Some((last, piece)) if *last == its => piece.end = at + 1,
                _ => pieces.push((its, at..at + 1)),
            }
        }
        pieces.into_iter().map(|(key, piece)| (key, self.piece(piece))).collect()
    }

    /// The glyphs `at` as a run of their own, with the letters they stand
    /// for.
    fn piece(&self, at: Range<usize>) -> GlyphRun {
        let letters = self.letters.as_deref().and_then(|letters| {
            let of = letters.of.get(at.clone())?.into();
            Some(Box::new(Letters { text: Arc::clone(&letters.text), of }))
        });
        GlyphRun {
            font: self.font.clone(),
            size: self.size,
            coords: Arc::clone(&self.coords),
            glyphs: self.glyphs[at].to_vec(),
            one_position: self.one_position,
            letters,
        }
    }
}

/// A run as the scene keeps it, in device pixels.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub(crate) font: Font,
    pub(crate) size: f32,
    pub(crate) coords: Arc<[i16]>,
    pub(crate) glyphs: Arc<[Glyph]>,
    pub(crate) one_position: bool,
    pub(crate) color: AlphaColor<Srgb>,
    pub(crate) antialias: Antialias,
    /// The run as it was given, in a scene for paper.
    pub(crate) spelled: Option<Arc<Spelled>>,
}

impl Run {
    /// The pixels the run is drawn in: each glyph's box (`Font::extent`),
    /// grown by two pixels for rounding to the pixel grid and the LCD
    /// filter's reach.
    pub(crate) fn bounds(&self) -> Bounds {
        if self.glyphs.is_empty() {
            return Bounds::EMPTY;
        }
        // Where the glyphs begin, from the first to the last across and
        // down: the box round them all is that of these four.
        let from = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        let [x0, y0, x1, y1] = self.glyphs.iter().fold(from, |[x0, y0, x1, y1], glyph| {
            [x0.min(glyph.x), y0.min(glyph.y), x1.max(glyph.x), y1.max(glyph.y)]
        });
        let [left, top, right, bottom] = self.font.extent(self.size);
        Bounds::around(vello_common::kurbo::Rect::new(
            f64::from(x0 + left) - 2.0,
            f64::from(y0 + top) - 2.0,
            f64::from(x1 + right) + 2.0,
            f64::from(y1 + bottom) + 2.0,
        ))
    }
}

/// A glyph's coverage: its pixels' coverage, one byte each in gray and
/// three in LCD (red, green and blue), and where its top left lies from
/// the glyph's pixel on the baseline. A glyph painted in color holds its
/// pixels in `rgba` instead, and no coverage.
#[derive(Debug)]
pub(crate) struct Coverage {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u16,
    pub(crate) height: u16,
    /// Bytes a pixel: 1 for gray, 3 for LCD, 4 for a color glyph's `rgba`.
    pub(crate) depth: u8,
    pub(crate) values: Box<[u8]>,
    /// The pixels of a glyph painted in color, premultiplied, to be
    /// composed as they are; `values` is empty then.
    pub(crate) rgba: Option<Arc<Pixmap>>,
}

impl Coverage {
    fn empty(depth: u8) -> Self {
        Self { left: 0, top: 0, width: 0, height: 0, depth, values: Box::new([]), rgba: None }
    }

    /// The bytes the cache counts for the entry.
    pub(crate) fn bytes(&self) -> usize {
        let pixels = self.rgba.as_ref().map_or(0, |pixmap| pixmap.data_as_u8_slice().len());
        self.values.len() + pixels + std::mem::size_of::<Self>()
    }
}

/// A glyph of a run placed in device pixels: its coverage's top left.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) coverage: Arc<Coverage>,
}

/// What a glyph's coverage is cached by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    font: u64,
    glyph: u32,
    size: u32,
    coords: Arc<[i16]>,
    /// Quarters of a pixel the glyph's origin lies past a whole pixel.
    phase: u8,
    antialias: Antialias,
    /// Whether the glyph is painted in color, as a strike.
    color: bool,
    /// For a glyph painted in color whose paint graph uses the text's
    /// color: that color as 8-bit RGBA. Strikes that do not use it are kept
    /// once, whatever the text's color.
    foreground: Option<[u8; 4]>,
}

/// What a hinting instance is kept by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HintKey {
    font: u64,
    size: u32,
    coords: Arc<[i16]>,
}

enum Entry {
    /// A thread is rasterizing it; the others wait.
    Pending,
    Ready {
        coverage: Arc<Coverage>,
        used: u64,
    },
}

/// The hinting instances made lately, each with when it was last used.
#[derive(Default)]
struct Hinting {
    instances: HashMap<HintKey, (Option<Arc<HintingInstance>>, u64)>,
    clock: u64,
}

impl Hinting {
    /// The instance kept for `key`, marked as used now.
    fn get(&mut self, key: &HintKey) -> Option<Option<Arc<HintingInstance>>> {
        self.clock += 1;
        let now = self.clock;
        self.instances.get_mut(key).map(|(instance, used)| {
            *used = now;
            instance.clone()
        })
    }

    /// Keeps `made` for `key`, or what another thread kept meanwhile,
    /// dropping the least recently used past [`HINTING_KEPT`].
    fn keep(
        &mut self,
        key: HintKey,
        made: Option<Arc<HintingInstance>>,
    ) -> Option<Arc<HintingInstance>> {
        self.clock += 1;
        let now = self.clock;
        let kept = self.instances.entry(key).or_insert((made, now)).0.clone();
        while self.instances.len() > HINTING_KEPT {
            let oldest = self
                .instances
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { break };
            self.instances.remove(&oldest);
        }
        kept
    }
}

#[derive(Default)]
struct ShardState {
    entries: HashMap<Key, Entry>,
    bytes: usize,
    clock: u64,
}

#[derive(Default)]
struct Shard {
    state: Mutex<ShardState>,
    ready: Condvar,
}

/// The coverage of every glyph drawn lately, shared by the threads that
/// draw tiles.
pub(crate) struct GlyphCache {
    shards: Box<[Shard]>,
    level: Level,
    /// Bytes of coverage kept at scale 1.
    budget: usize,
    /// The largest scale a run has been drawn at, as `f32` bits: positive
    /// floats order as their bits do.
    largest_scale: AtomicU32,
    hinting: Mutex<Hinting>,
    contexts: Mutex<Vec<(RenderContext, Resources)>>,
}

impl fmt::Debug for GlyphCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlyphCache").field("level", &self.level).finish_non_exhaustive()
    }
}

/// Takes a pending entry out again unless the rasterization finished, so a
/// panic while rasterizing leaves no entry for others to wait on forever:
/// the next asker tries again.
struct PendingGuard<'a> {
    shard: &'a Shard,
    key: Option<Key>,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            let mut state = self.shard.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.entries.remove(&key);
            drop(state);
            self.shard.ready.notify_all();
        }
    }
}

impl GlyphCache {
    /// A cache that rasterizes at the SIMD `level`.
    pub(crate) fn new(level: Level) -> Self {
        let budget = tuned("glyphs", MIB_AT_SCALE_1) << 20;
        Self::with_budget(level, usize::try_from(budget).unwrap_or(usize::MAX))
    }

    /// A cache that keeps `budget` bytes of coverage at scale 1.
    fn with_budget(level: Level, budget: usize) -> Self {
        Self {
            shards: (0..SHARDS).map(|_| Shard::default()).collect(),
            level,
            budget,
            largest_scale: AtomicU32::new(1.0f32.to_bits()),
            hinting: Mutex::default(),
            contexts: Mutex::new(Vec::new()),
        }
    }

    /// Places each glyph of `run`, whose scene is at `scale`, rasterizing
    /// those not yet cached.
    pub(crate) fn place(&self, run: &Run, scale: f64) -> Vec<Placed> {
        // The budget grows with the scale up to the largest a display has.
        #[expect(clippy::cast_possible_truncation, reason = "held to a small number")]
        let scale = if scale >= 1.0 { (scale as f32).min(LARGEST_SCALE) } else { 1.0 };
        self.largest_scale.fetch_max(scale.to_bits(), Ordering::Relaxed);
        let positions: f32 = if run.one_position { 1.0 } else { 4.0 };
        run.glyphs
            .iter()
            .map(|glyph| {
                // Whole quarters of a pixel (or whole pixels), and the
                // baseline on a whole pixel.
                let steps = (glyph.x * positions).round();
                let whole = (steps / positions).floor();
                #[expect(clippy::cast_possible_truncation, reason = "held below 4")]
                #[expect(clippy::cast_sign_loss, reason = "a remainder by a positive number")]
                let phase = (steps - whole * positions) as u8;
                let paint = run.font.paint(glyph.id);
                let color = matches!(paint, Paint::Color { .. });
                let key = Key {
                    font: run.font.inner.id,
                    glyph: glyph.id,
                    size: run.size.to_bits(),
                    coords: Arc::clone(&run.coords),
                    phase,
                    // A color glyph has no stripes of its own to cover.
                    antialias: if color { Antialias::Gray } else { run.antialias },
                    color,
                    // Only a strike that uses the text's color depends on it.
                    foreground: matches!(paint, Paint::Color { foreground: true })
                        .then(|| run.color.to_rgba8().to_u8_array()),
                };
                let coverage = self.get(&run.font, key);
                #[expect(clippy::cast_possible_truncation, reason = "device pixels fit an i32")]
                let (x, y) = (whole as i32, glyph.y.round() as i32);
                Placed {
                    x: x.saturating_add(coverage.left),
                    y: y.saturating_add(coverage.top),
                    coverage,
                }
            })
            .collect()
    }

    /// The coverage `key` names: from the cache, or rasterized now by this
    /// thread, or by another one this thread waits for.
    fn get(&self, font: &Font, key: Key) -> Arc<Coverage> {
        let shard = self.shard(&key);
        let mut state = shard.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            state.clock += 1;
            let now = state.clock;
            match state.entries.get_mut(&key) {
                Some(Entry::Ready { coverage, used }) => {
                    *used = now;
                    return Arc::clone(coverage);
                }
                Some(Entry::Pending) => {
                    state = shard.ready.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
                None => break,
            }
        }
        state.entries.insert(key.clone(), Entry::Pending);
        drop(state);

        let mut guard = PendingGuard { shard, key: Some(key.clone()) };
        let coverage = Arc::new(self.rasterize(font, &key));
        guard.key = None;

        let mut state = shard.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.clock += 1;
        let used = state.clock;
        state.bytes += coverage.bytes();
        state.entries.insert(key, Entry::Ready { coverage: Arc::clone(&coverage), used });
        self.evict(&mut state);
        drop(state);
        shard.ready.notify_all();
        coverage
    }

    /// The bytes of the glyphs' coverage.
    pub(crate) fn bytes(&self) -> usize {
        let held = |shard: &Shard| shard.state.lock().unwrap_or_else(PoisonError::into_inner).bytes;
        self.shards.iter().map(held).sum()
    }

    /// Drops every glyph's coverage and what rasterizing keeps for the
    /// next one, as when memory is low.
    pub(crate) fn trim(&self) {
        for shard in &self.shards {
            let mut state = shard.state.lock().unwrap_or_else(PoisonError::into_inner);
            // A glyph another thread rasterizes now is waited for.
            state.entries.retain(|_, entry| matches!(entry, Entry::Pending));
            state.entries.shrink_to_fit();
            state.bytes = 0;
        }
        self.hinting.lock().unwrap_or_else(PoisonError::into_inner).instances.clear();
        self.contexts.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// The shard that keeps `key`.
    fn shard(&self, key: &Key) -> &Shard {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        #[expect(clippy::cast_possible_truncation, reason = "only the low bits pick a shard")]
        let at = hasher.finish() as usize % SHARDS;
        &self.shards[at]
    }

    /// Drops the least recently used glyphs of a shard while it holds more
    /// than its part of the budget. A run being drawn keeps its glyphs'
    /// coverage alive through its own `Arc`s.
    fn evict(&self, state: &mut ShardState) {
        let scale = f32::from_bits(self.largest_scale.load(Ordering::Relaxed));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small scale"
        )]
        let factor = (scale * scale).ceil() as usize;
        let budget = self.budget.saturating_mul(factor.max(1)) / SHARDS;
        while state.bytes > budget {
            let oldest = state
                .entries
                .iter()
                .filter_map(|(key, entry)| match entry {
                    Entry::Ready { used, .. } => Some((*used, key)),
                    Entry::Pending => None,
                })
                .min_by_key(|(used, _)| *used)
                .map(|(_, key)| key.clone());
            let Some(oldest) = oldest else { break };
            if let Some(Entry::Ready { coverage, .. }) = state.entries.remove(&oldest) {
                state.bytes -= coverage.bytes();
            }
        }
    }

    /// The light-hinting instance for a font at a size and variation, made
    /// once; `None` where the font cannot be hinted, which draws unhinted.
    fn hinting(&self, font: &Font, size: f32, coords: &Arc<[i16]>) -> Option<Arc<HintingInstance>> {
        let key = HintKey { font: font.inner.id, size: size.to_bits(), coords: Arc::clone(coords) };
        if let Some(found) = self.hinting.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return found;
        }
        let face = font.face();
        let location: Vec<F2Dot14> = coords.iter().map(|&bits| F2Dot14::from_bits(bits)).collect();
        let options = HintingOptions {
            engine: Engine::AutoFallback,
            target: Target::Smooth {
                mode: SmoothMode::Light,
                symmetric_rendering: true,
                preserve_linear_metrics: true,
            },
        };
        let made = HintingInstance::new(
            &face.outline_glyphs(),
            Size::new(size),
            LocationRef::new(&location),
            options,
        )
        .ok()
        .map(Arc::new);
        self.hinting.lock().unwrap_or_else(PoisonError::into_inner).keep(key, made)
    }

    /// Rasterizes the glyph `key` names.
    fn rasterize(&self, font: &Font, key: &Key) -> Coverage {
        measure!(crate::measure::glyph());
        let lcd = match key.antialias {
            Antialias::Gray => None,
            Antialias::Lcd(order) => Some(order),
        };
        let depth = if lcd.is_some() { 3 } else { 1 };
        let size = f32::from_bits(key.size);
        if key.color
            && let Some(painted) =
                self.rasterize_color(font, key, size, key.foreground.unwrap_or([0, 0, 0, 255]))
        {
            return painted;
        }
        let Some(path) = self.outline(font, key.glyph, size, &key.coords) else {
            return Coverage::empty(depth);
        };
        // The rasterization grid: device pixels, three times as fine
        // across an LCD panel's stripes.
        let (across, down) = match lcd {
            Some(order) if order.vertical() => (1.0, 3.0),
            Some(_) => (3.0, 1.0),
            None => (1.0, 1.0),
        };
        let shift = f64::from(key.phase) / 4.0;
        let grid = Affine::new([across, 0.0, 0.0, down, shift * across, 0.0]);
        let path = grid * path;
        let Some([x0, y0, x1, y1]) = control_box(&path) else {
            return Coverage::empty(depth);
        };
        // Whole pixels around it, with the filter's reach of two stripes on
        // the stripes' sides.
        let (reach_x, reach_y) =
            (if across > 1.0 { 2.0 } else { 0.0 }, if down > 1.0 { 2.0 } else { 0.0 });
        let pixel = |low: f64, high: f64, step: f64, reach: f64| {
            ((((low - reach) / step).floor()), (((high + reach) / step).ceil()))
        };
        let (left, right) = pixel(x0, x1, across, reach_x);
        let (top, bottom) = pixel(y0, y1, down, reach_y);
        let largest = (4.0 * f64::from(size) + 16.0).min(LARGEST_SIDE);
        if !(right - left <= largest && bottom - top <= largest) {
            return Coverage::empty(depth);
        }
        let (Ok(width), Ok(height)) = (pixels(right - left), pixels(bottom - top)) else {
            return Coverage::empty(depth);
        };
        let (Ok(grid_width), Ok(grid_height)) =
            (pixels((right - left) * across), pixels((bottom - top) * down))
        else {
            return Coverage::empty(depth);
        };
        let fine = self.fill(&path, (left * across, top * down), grid_width, grid_height);
        let values = match lcd {
            None => fine,
            Some(order) => filter(&fine, grid_width, grid_height, order),
        };
        #[expect(clippy::cast_possible_truncation, reason = "a glyph's place fits an i32")]
        let (left, top) = (left as i32, top as i32);
        Coverage { left, top, width, height, depth, values: values.into_boxed_slice(), rgba: None }
    }

    /// The glyph's outline at `size` pixels an em, with light hinting where
    /// the font allows it, in device pixels with y down; `None` for a glyph
    /// the font lacks or cannot draw.
    fn outline(&self, font: &Font, glyph: u32, size: f32, coords: &Arc<[i16]>) -> Option<BezPath> {
        let face = font.face();
        let outlines = face.outline_glyphs();
        let outline = outlines.get(GlyphId::new(glyph))?;
        let mut pen = Pen(BezPath::new());
        let drawn = match self.hinting(font, size, coords) {
            Some(instance) => outline.draw(DrawSettings::hinted(&instance, false), &mut pen),
            None => {
                let location: Vec<F2Dot14> =
                    coords.iter().map(|&bits| F2Dot14::from_bits(bits)).collect();
                outline.draw(
                    DrawSettings::unhinted(Size::new(size), LocationRef::new(&location)),
                    &mut pen,
                )
            }
        };
        drawn.ok().map(|_| font.leaned(pen.0))
    }

    /// A reset context and its resources for drawing `width` by `height`
    /// pixels: a pooled one where the size fits, which `put_back` returns.
    fn take_context(&self, width: u16, height: u16) -> (RenderContext, Resources, bool) {
        let fits = width <= RASTER && height <= RASTER;
        let pooled = if fits {
            self.contexts.lock().unwrap_or_else(PoisonError::into_inner).pop()
        } else {
            None
        };
        let settings = RenderSettings { level: self.level, num_threads: 0 };
        let (mut context, resources) = pooled.unwrap_or_else(|| {
            let (w, h) = if fits { (RASTER, RASTER) } else { (width, height) };
            (RenderContext::new_with(w, h, settings), Resources::new())
        });
        context.reset();
        (context, resources, fits)
    }

    /// Keeps a context `take_context` made for another glyph, if it is of
    /// the pooled size.
    fn put_back(&self, context: RenderContext, resources: Resources, fits: bool) {
        if fits {
            self.contexts.lock().unwrap_or_else(PoisonError::into_inner).push((context, resources));
        }
    }

    /// The coverage of `path` over `width` by `height` grid cells whose top
    /// left is at `origin`, one byte a cell, row by row.
    fn fill(&self, path: &BezPath, origin: (f64, f64), width: u16, height: u16) -> Vec<u8> {
        let (mut context, mut resources, fits) = self.take_context(width, height);
        context.set_transform(Affine::translate((-origin.0, -origin.1)));
        context.set_paint(PaintType::Solid(AlphaColor::<Srgb>::WHITE));
        context.fill_path(path);
        let mut pixmap = Pixmap::new(width, height);
        context.render(&mut pixmap, &mut resources);
        self.put_back(context, resources, fits);
        pixmap.data().iter().map(|pixel| pixel.a).collect()
    }

    /// The strike of a glyph painted in color, or `None` where the font's
    /// paint graph is broken, which leaves the glyph to its outline.
    fn rasterize_color(
        &self,
        font: &Font,
        key: &Key,
        size: f32,
        foreground: [u8; 4],
    ) -> Option<Coverage> {
        // The glyph's box: the face's, as for coverage, on the pixel grid.
        let [left, top, right, bottom] = font.extent(size);
        let shift = f64::from(key.phase) / 4.0;
        let (left, top) = ((f64::from(left) + shift).floor(), f64::from(top).floor());
        let (right, bottom) = ((f64::from(right) + shift).ceil(), f64::from(bottom).ceil());
        let largest = (4.0 * f64::from(size) + 16.0).min(COLOR_LARGEST_SIDE);
        if !(right - left <= largest && bottom - top <= largest) {
            return Some(Coverage::empty(1));
        }
        let (Ok(width), Ok(height)) = (pixels(right - left), pixels(bottom - top)) else {
            return Some(Coverage::empty(1));
        };
        let (mut context, mut resources, fits) = self.take_context(width, height);
        let drawn = strike::draw(
            &mut context,
            &mut resources,
            &font.face(),
            key.glyph,
            &strike::Place {
                size,
                coords: &key.coords,
                // Where the glyph's origin lies in the strike, in pixels.
                origin: (shift - left, -top),
                width,
                height,
                foreground,
                painted_at_most: strike::MOST_PIXELS_PAINTED,
            },
        );
        self.put_back(context, resources, fits);
        let (pixmap, x, y) = drawn?;
        #[expect(clippy::cast_possible_truncation, reason = "a glyph's place fits an i32")]
        let (left, top) = (left as i32 + x, top as i32 + y);
        let Some(pixmap) = pixmap else { return Some(Coverage::empty(1)) };
        Some(Coverage {
            left,
            top,
            width: pixmap.width(),
            height: pixmap.height(),
            depth: 4,
            values: Box::new([]),
            rgba: Some(Arc::new(pixmap)),
        })
    }
}

/// `span` grid cells as a count, or an error past a context's reach.
fn pixels(span: f64) -> Result<u16, ()> {
    if span.is_finite() && (0.0..=f64::from(u16::MAX)).contains(&span) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked above"
        )]
        Ok(span as u16)
    } else {
        Err(())
    }
}

/// The box around a path's points, control points included: no smaller
/// than the outline's, and found with comparisons alone.
fn control_box(path: &BezPath) -> Option<[f64; 4]> {
    let mut points = path.elements().iter().flat_map(|element| {
        use vello_common::kurbo::PathEl;
        let points: &[Point] = match element {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => std::slice::from_ref(p),
            PathEl::QuadTo(..) | PathEl::CurveTo(..) | PathEl::ClosePath => &[],
        };
        let curve: [Option<Point>; 3] = match *element {
            PathEl::QuadTo(a, b) => [Some(a), Some(b), None],
            PathEl::CurveTo(a, b, c) => [Some(a), Some(b), Some(c)],
            _ => [None; 3],
        };
        points.iter().copied().chain(curve.into_iter().flatten()).collect::<Vec<_>>()
    });
    let first = points.next()?;
    let mut out = [first.x, first.y, first.x, first.y];
    for point in points {
        out = [out[0].min(point.x), out[1].min(point.y), out[2].max(point.x), out[3].max(point.y)];
    }
    out.iter().all(|value| value.is_finite()).then_some(out)
}

/// LCD coverage from coverage three times as fine across the stripes: each
/// stripe's coverage through the five-tap filter, in integers, three bytes
/// a pixel, red, green and blue, whatever order the stripes lie in.
fn filter(fine: &[u8], width: u16, height: u16, order: Subpixel) -> Vec<u8> {
    let (width, height) = (usize::from(width), usize::from(height));
    let at = |x: isize, y: isize| -> u32 {
        if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
            0
        } else {
            u32::from(fine[y as usize * width + x as usize])
        }
    };
    let (pixels_across, pixels_down) =
        if order.vertical() { (width, height / 3) } else { (width / 3, height) };
    let mut out = Vec::with_capacity(pixels_across * pixels_down * 3);
    for py in 0..pixels_down {
        for px in 0..pixels_across {
            let mut stripes = [0u8; 3];
            for (stripe, value) in stripes.iter_mut().enumerate() {
                // The stripe's cell in the fine grid, and its neighbors
                // along the stripes' axis.
                let (x, y) = if order.vertical() {
                    (px as isize, (py * 3 + stripe) as isize)
                } else {
                    ((px * 3 + stripe) as isize, py as isize)
                };
                let sum: u32 = LCD_FILTER
                    .iter()
                    .enumerate()
                    .map(|(tap, weight)| {
                        let offset = tap as isize - 2;
                        let cell =
                            if order.vertical() { at(x, y + offset) } else { at(x + offset, y) };
                        weight * cell
                    })
                    .sum();
                // At most 255 * 256, so the rounded quotient is a byte.
                #[expect(clippy::cast_possible_truncation, reason = "at most 255")]
                let filtered = ((sum + 128) >> 8) as u8;
                *value = filtered;
            }
            if order.reversed() {
                stripes.reverse();
            }
            out.extend_from_slice(&stripes);
        }
    }
    out
}

/// Collects a glyph's outline in device pixels, y down.
struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), -f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), -f64::from(y)));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx0), -f64::from(cy0)), (f64::from(x), -f64::from(y)));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(cx0), -f64::from(cy0)),
            (f64::from(cx1), -f64::from(cy1)),
            (f64::from(x), -f64::from(y)),
        );
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}

/// The outline of `glyph` at `size` pixels an em, unhinted, in pixels with
/// y down, for text drawn rotated or skewed, which is drawn as paths.
pub(crate) fn outline_path(font: &Font, glyph: u32, size: f32, coords: &[i16]) -> Option<BezPath> {
    let face = font.face();
    let outlines = face.outline_glyphs();
    let outline = outlines.get(GlyphId::new(glyph))?;
    let location: Vec<F2Dot14> = coords.iter().map(|&bits| F2Dot14::from_bits(bits)).collect();
    let mut pen = Pen(BezPath::new());
    outline
        .draw(DrawSettings::unhinted(Size::new(size), LocationRef::new(&location)), &mut pen)
        .ok()?;
    Some(font.leaned(pen.0))
}

#[cfg(test)]
pub(crate) mod tests;
