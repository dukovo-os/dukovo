// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing a scene in tiles of one fixed grid.
//!
//! A target is cut into square tiles of [`TILE`] pixels, anchored at its
//! top left. Each tile is drawn by a single-threaded vello_cpu context of
//! the tile's size, translated by the tile's place, so a tile's pixels
//! depend only on the scene and on where the tile is: whichever thread
//! draws it, and however many draw, the bytes are the same (sections 36.3
//! and 38.4). Of a tile that damage touches only the damaged part is drawn,
//! rounded out to vello_cpu's own tiles of four pixels, by the same context
//! at the same place, so its pixels are those of the tile drawn whole. Small
//! damage is drawn by the calling thread alone; larger damage goes to
//! [`TileWorkers`], which DukUI implements over its CPU pool.
//!
//! Shadows and blurred groups need pixels beyond a tile, so they are drawn
//! first, each apart at its own size, and composited by each tile they
//! touch as pictures. Glyph runs are placed first too, their glyphs
//! rasterized into the shared glyph cache once, and each tile paints the
//! part of a run it holds from that coverage (`text`). Sprites are laid
//! straight onto a tile's pixels, between what the context draws (`sprites`,
//! `board`).

use std::sync::Arc;
use std::sync::{Mutex, PoisonError};
use std::vec::Vec;

use vello_common::color::{AlphaColor, Srgb};
use vello_common::fearless_simd::Level;
use vello_common::kurbo::{Affine, Rect};
use vello_common::mask::Mask;
use vello_common::paint::{Image, ImageSource, PaintType};
use vello_common::peniko::{Extend, ImageQuality, ImageSampler};
use vello_common::pixmap::Pixmap;
use vello_cpu::{RenderContext, RenderMode, RenderSettings, Resources};

use crate::effects;
use crate::glyph::{GlyphCache, Placed};
use crate::live;
use crate::scene::{BlendMode, Bounds, Brush, Fill, Geometry, GroupKind, Item, Posed};
use crate::scene::{Scene, Shadow};
use crate::sprite::Sprite;
use crate::tuning::tuned;

mod board;
mod lay;
mod sprites;
mod stack;
mod text;

pub use stack::{Content, Picture, Piece};

use board::Board;
use text::TextTools;

/// The width and height of a tile in pixels: a multiple of vello_cpu's
/// tiles of four, so a tile's strips align with the target's.
pub const TILE: u16 = 256;

/// The width and height in pixels of vello_cpu's own tiles, which it
/// composites whole: a part of a tile is drawn from and to their edges.
const BLOCK: u16 = 4;

/// Damage of at most as many pixels as this many tiles have is drawn on the
/// calling thread alone, where handing it out would cost more than it saves.
const CALLING_THREAD_TILES: u64 = 4;

/// Threads that draw a frame's tiles: DukUI's CPU pool, or the calling
/// thread alone.
pub trait TileWorkers: Sync {
    /// Calls `piece` once for each number from 0 to `pieces`, on any of
    /// the threads, the calling one included, and returns when every
    /// call has returned.
    fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync));
}

/// Draws every tile on the calling thread.
#[derive(Clone, Copy, Debug, Default)]
pub struct CallingThread;

impl TileWorkers for CallingThread {
    fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        (0..pieces).for_each(piece);
    }
}

/// A rectangle of whole device pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PixelRect {
    /// Its left edge.
    pub x: u16,
    /// Its top edge.
    pub y: u16,
    /// Its width.
    pub width: u16,
    /// Its height.
    pub height: u16,
}

/// What a frame draws of one tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    /// The tile's top left corner.
    tile: (u16, u16),
    /// The target's pixels it draws, all of them in the tile.
    area: PixelRect,
}

impl Part {
    /// The bytes of its pixels.
    fn bytes(&self) -> usize {
        usize::from(self.area.width) * usize::from(self.area.height) * 4
    }

    fn bounds(&self) -> Bounds {
        let [x, y, width, height] =
            [self.area.x, self.area.y, self.area.width, self.area.height].map(i32::from);
        Bounds { x0: x, y0: y, x1: x + width, y1: y + height }
    }
}

/// The order of a pixel's bytes in memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// Red, green, blue, alpha: the renderer's own, which pictures keep.
    #[default]
    Rgba,
    /// Blue, green, red, alpha: `wl_shm`'s `ARGB8888` on a little-endian
    /// processor, a window's buffers (section 35.3).
    Bgra,
}

/// Premultiplied sRGB pixels at 8 bits a channel, red first unless
/// [`Pixels::with_order`] says otherwise, in rows `stride` bytes apart:
/// what a scene is drawn into.
#[derive(Debug)]
pub struct Pixels<'a> {
    data: &'a mut [u8],
    width: u16,
    height: u16,
    stride: usize,
    order: Order,
}

impl<'a> Pixels<'a> {
    /// Pixels in `data`, or `None` where a row is narrower than `width`
    /// pixels or `data` is too short for `height` rows.
    #[must_use]
    pub fn new(data: &'a mut [u8], width: u16, height: u16, stride: usize) -> Option<Self> {
        let row = usize::from(width) * 4;
        let needed = match height {
            0 => 0,
            rows => stride.checked_mul(usize::from(rows) - 1)?.checked_add(row)?,
        };
        (stride >= row && data.len() >= needed).then_some(Self {
            data,
            width,
            height,
            stride,
            order: Order::Rgba,
        })
    }

    /// The same pixels, their bytes in `order`. A tile is drawn in the
    /// renderer's order and swapped as it is copied in, so text drawn in
    /// a display's stripes keeps them.
    #[must_use]
    pub fn with_order(self, order: Order) -> Self {
        Self { order, ..self }
    }

    /// The width in pixels.
    #[must_use]
    pub fn width(&self) -> u16 {
        self.width
    }

    /// The height in pixels.
    #[must_use]
    pub fn height(&self) -> u16 {
        self.height
    }
}

/// A shadow, a blurred group or a sprite inside a faded one, drawn apart:
/// its pixels and where they go.
#[derive(Clone, Debug)]
struct Drawn {
    pixmap: Arc<Pixmap>,
    x: i32,
    y: i32,
}

/// What a frame's tiles share, made before any of them: the shadows,
/// blurred groups and sprites drawn apart, and the glyph runs placed, by the
/// index of their item, in order.
#[derive(Debug, Default)]
struct Prepared {
    drawn: Vec<(usize, Drawn)>,
    placed: Vec<(usize, Vec<Placed>)>,
    /// The live scenes, each as it is in this frame.
    live: Vec<(usize, Live)>,
    /// Whether something blends with what is beneath it, other than by
    /// covering it.
    blends: bool,
}

impl Prepared {
    fn drawn(&self, index: usize) -> Option<&Drawn> {
        find(&self.drawn, index)
    }

    fn placed(&self, index: usize) -> &[Placed] {
        find(&self.placed, index).map_or(&[], Vec::as_slice)
    }

    fn live(&self, index: usize) -> Option<&Live> {
        find(&self.live, index)
    }

    fn insert(&mut self, index: usize, drawn: Drawn) {
        let at = self.drawn.partition_point(|(other, _)| *other < index);
        self.drawn.insert(at, (index, drawn));
    }
}

/// What a live scene shows in one frame, whatever it is given to show while
/// that is drawn.
#[derive(Debug)]
enum Live {
    /// Drawn in its place, this far moved, with what that needs.
    Moved { scene: Arc<Scene>, prepared: Prepared, by: (i32, i32) },
    /// Drawn apart, since it is turned, or larger or smaller than its pixels.
    Posed(Posed),
}

/// The value kept for `index` in a list sorted by index.
fn find<T>(list: &[(usize, T)], index: usize) -> Option<&T> {
    list.binary_search_by_key(&index, |(at, _)| *at).ok().map(|found| &list[found].1)
}

/// What one thread draws a tile with, kept between frames.
#[derive(Debug)]
struct Tools {
    context: RenderContext,
    /// The pixels of a tile's parts, one part after another.
    pixels: Vec<u8>,
    /// Those in which the context draws many of the parts at once.
    together: Vec<u8>,
    resources: Resources,
    /// A second context and its pixels, for masks: made at the first mask.
    mask: Option<(RenderContext, Pixmap)>,
    text: TextTools,
}

/// Draws scenes into pixels, in tiles.
#[derive(Debug)]
pub struct Renderer {
    level: Level,
    /// Tile contexts not in use, for any thread to take.
    spare: Mutex<Vec<Tools>>,
    glyphs: GlyphCache,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    /// A renderer at the best SIMD level the processor has.
    #[must_use]
    pub fn new() -> Self {
        Self::with_level(Level::new())
    }

    /// A renderer at `level`: tests pass `Level::fallback()`, so golden
    /// images are the scalar path's (section 40.2).
    #[must_use]
    pub fn with_level(level: Level) -> Self {
        Self { level, spare: Mutex::new(Vec::new()), glyphs: GlyphCache::new(level) }
    }

    /// The instructions it draws with.
    pub(crate) fn level(&self) -> Level {
        self.level
    }

    /// The bytes of the glyphs' coverage it keeps.
    #[must_use]
    pub fn glyph_bytes(&self) -> usize {
        self.glyphs.bytes()
    }

    /// Gives back the glyphs' coverage and the tiles' scratch, which the
    /// next frame makes again, as when memory is low.
    pub fn trim(&self) {
        self.glyphs.trim();
        self.spare.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Draws `scene` into `target` over the pixels of `damage` (all of them
    /// where it is `None`), replacing them. Up to three pixels on each side
    /// of the damage are drawn with it, as a whole draw would draw them.
    pub fn draw(
        &self,
        scene: &Scene,
        target: &mut Pixels<'_>,
        damage: Option<PixelRect>,
        workers: &dyn TileWorkers,
    ) {
        let whole = PixelRect { x: 0, y: 0, width: target.width, height: target.height };
        let piece =
            Piece { content: Content::Scene { scene, at: (0, 0) }, clip: None, opacity: 1.0 };
        self.draw_stack(&[piece], target, &[damage.unwrap_or(whole)], workers);
    }

    /// Draws `stack`, each piece over those before it, into `target` over
    /// the pixels of the rectangles of `damage`, replacing them, and those
    /// up to three pixels around as [`Renderer::draw`] does.
    pub fn draw_stack(
        &self,
        stack: &[Piece<'_>],
        target: &mut Pixels<'_>,
        damage: &[PixelRect],
        workers: &dyn TileWorkers,
    ) {
        let (width, height) = (target.width, target.height);
        let parts = parts_of(damage, width, height);
        if parts.is_empty() {
            return;
        }
        measure!(count_drawn(&parts, stack));
        let pixels: u64 = parts.iter().map(|part| part.area.area()).sum();
        let alone = tuned("alone", CALLING_THREAD_TILES) * u64::from(TILE) * u64::from(TILE);
        let workers: &dyn TileWorkers = if pixels <= alone { &CallingThread } else { workers };
        let canvas = Bounds { x0: 0, y0: 0, x1: i32::from(width), y1: i32::from(height) };
        let bounds = stack::bounds_of_pieces(stack);
        // Where the group that is faded as one ends, while in one.
        let mut faded = 0;
        let prepared: Vec<Prepared> = stack
            .iter()
            .zip(&bounds)
            .enumerate()
            .map(|(at, (piece, &shown))| match piece.content {
                Content::Scene { scene, at: (right, down) } => {
                    let shift = |bounds: Bounds| bounds.shifted(-right, -down);
                    let areas = Areas::of(&parts, shown, shift);
                    let apart = piece.opacity < 1.0 || at < faded;
                    self.prepare((scene, (0, 0), apart), &areas, shift(canvas), workers)
                }
                Content::Picture { .. } => Prepared::default(),
                Content::Group { members } => {
                    if piece.opacity < 1.0 {
                        faded = faded.max(at + 1 + members);
                    }
                    Prepared::default()
                }
            })
            .collect();
        let touched = bounds.iter().fold(Bounds::EMPTY, |all, piece| all.union(*piece));

        let (stride, order) = (target.stride, target.order);
        let band_bytes = stride.saturating_mul(usize::from(TILE));
        let bands: Vec<Mutex<&mut [u8]>> =
            target.data.chunks_mut(band_bytes).map(Mutex::new).collect();
        let tiles: Vec<&[Part]> = parts.chunk_by(|one, other| one.tile == other.tile).collect();
        workers.run(tiles.len(), &|tile| {
            let parts = tiles[tile];
            let band = &bands[usize::from(parts[0].tile.1 / TILE)];
            let band = || band.lock().unwrap_or_else(PoisonError::into_inner);
            if !parts.iter().any(|part| part.bounds().meets(touched)) {
                parts.iter().for_each(|part| clear_part(part, &mut band(), stride));
                return;
            }
            let mut tools = self.take();
            let on_top = lay::on_top(stack, &bounds, parts[0].tile);
            let (under, on_top) = stack.split_at(stack.len() - on_top);
            self.draw_tile((under, &prepared, &bounds), parts, &mut tools);
            let mut drawn = tools.pixels.as_slice();
            let mut band = band();
            for part in parts {
                let pixels = drawn.split_off(..part.bytes()).unwrap_or_default();
                lay::copy(part, pixels, (&mut band, stride), order, self.level);
                for (piece, bounds) in on_top.iter().zip(&bounds[under.len()..]) {
                    lay::lay(piece, *bounds, part, (&mut band, stride), order, self.level);
                }
            }
            drop(band);
            self.give_back(tools);
        });
    }

    /// Takes a spare tile context, or makes one.
    fn take(&self) -> Tools {
        let spare = self.spare.lock().unwrap_or_else(PoisonError::into_inner).pop();
        spare.unwrap_or_else(|| Tools {
            context: RenderContext::new_with(TILE, TILE, self.settings()),
            pixels: Vec::new(),
            together: Vec::new(),
            resources: Resources::new(),
            mask: None,
            text: TextTools::default(),
        })
    }

    fn give_back(&self, tools: Tools) {
        self.spare.lock().unwrap_or_else(PoisonError::into_inner).push(tools);
    }

    fn settings(&self) -> RenderSettings {
        RenderSettings { level: self.level, num_threads: 0 }
    }

    /// Draws `parts`, all of one tile, into `tools.pixels`, one after another
    /// and each row after row: every piece of `stack` that meets them, with
    /// what `prepared` holds for it. The context is the whole tile's, so that
    /// a pixel comes out the same whatever parts of the tile are drawn.
    fn draw_tile(
        &self,
        (stack, prepared, bounds): (&[Piece<'_>], &[Prepared], &[Bounds]),
        parts: &[Part],
        tools: &mut Tools,
    ) {
        let Tools { context, pixels, together, resources, mask, text } = tools;
        let origin = (i32::from(parts[0].tile.0), i32::from(parts[0].tile.1));
        let bytes = parts.iter().map(Part::bytes).sum();
        if pixels.len() < bytes {
            pixels.resize(bytes, 0);
        }
        let in_tile = parts.iter().map(|part| part.bounds().shifted(-origin.0, -origin.1));
        let pixels = (pixels.as_mut_slice(), in_tile.collect(), together);
        let blends = prepared.iter().any(|prepared| prepared.blends);
        let board = &mut Board::new(context, resources, pixels, self.level, blends);
        board.place(origin);
        let meets = |bounds: Bounds| parts.iter().any(|part| bounds.meets(part.bounds()));
        // The groups open in the tile, each with the piece it ends before.
        let mut groups: Vec<(usize, stack::Opened)> = Vec::new();
        let mut at = 0;
        while at < stack.len() {
            while let Some((_, opened)) = groups.pop_if(|(end, _)| *end <= at) {
                stack::close(board, opened);
            }
            let (piece, prepared) = (&stack[at], &prepared[at]);
            if let Content::Group { members } = piece.content {
                let end = (at + 1 + members).min(stack.len());
                if meets(bounds[at]) {
                    groups.push((end, stack::open(board, piece)));
                    at += 1;
                } else {
                    at = end;
                }
                continue;
            }
            let shown = bounds[at];
            at += 1;
            if !meets(shown) {
                continue;
            }
            let opened = stack::open(board, piece);
            match piece.content {
                Content::Scene { scene, at } => {
                    let items = scene.items();
                    board.place((origin.0 - at.0, origin.1 - at.1));
                    Replay {
                        items,
                        prepared,
                        areas: &Areas::of(parts, shown, |area| area.shifted(-at.0, -at.1)),
                        by: (0, 0),
                        masks: MaskTools {
                            tools: &mut *mask,
                            settings: self.settings(),
                            size: (TILE, TILE),
                        },
                        text: &mut *text,
                    }
                    .replay(board, 0, items.len());
                    board.place(origin);
                }
                Content::Picture { picture, transform } => {
                    board.draw(shown, |context| {
                        stack::paint_picture(context, picture, transform);
                    });
                }
                Content::Group { .. } => {}
            }
            stack::close(board, opened);
        }
        while let Some((_, opened)) = groups.pop() {
            stack::close(board, opened);
        }
        board.finish();
    }

    /// Makes what the pixels of `areas` need before any tile: the pixels of
    /// sprites that show for the first time, then glyph runs placed and
    /// shadows drawn apart, all at once on `workers`, then sprites inside
    /// faded groups drawn apart, and blurred groups from the innermost, since
    /// a group draws what is inside it. The scene is drawn moved by `by`, and
    /// `apart` tells that all of it is in a faded group.
    fn prepare(
        &self,
        (scene, by, apart): (&Scene, (i32, i32), bool),
        areas: &Areas,
        canvas: Bounds,
        workers: &dyn TileWorkers,
    ) -> Prepared {
        let items = scene.items();
        let Needed { shadows, blurs, runs, sprites, live, blends } =
            needed((items, by, apart), areas);
        let mut prepared = Prepared { blends, ..Prepared::default() };
        for (index, apart) in sprites {
            let Item::Sprite(posed, bounds) = &items[index] else {
                unreachable!("`needed` lists sprites' indexes")
            };
            let drawn = self.prepare_sprite((posed, *bounds), apart, canvas, workers);
            if let Some(drawn) = drawn {
                prepared.insert(index, drawn);
            }
        }
        for live in live {
            self.prepare_live((items, live), areas, canvas, workers, &mut prepared);
        }
        if shadows.is_empty() && blurs.is_empty() && runs.is_empty() {
            return prepared;
        }
        let drawn: Vec<Mutex<Option<Drawn>>> = shadows.iter().map(|_| Mutex::new(None)).collect();
        let placed: Vec<Mutex<Vec<Placed>>> = runs.iter().map(|_| Mutex::default()).collect();
        workers.run(shadows.len() + runs.len(), &|piece| {
            if let Some(&(index, by)) = shadows.get(piece) {
                let Item::Shadow(shadow, bounds) = &items[index] else {
                    unreachable!("`needed` lists shadows' indexes")
                };
                let shadow = self.draw_shadow(shadow, *bounds, canvas, by);
                *drawn[piece].lock().unwrap_or_else(PoisonError::into_inner) = shadow;
            } else {
                let piece = piece - shadows.len();
                let Item::Glyphs(run, _) = &items[runs[piece]] else {
                    unreachable!("`needed` lists runs' indexes")
                };
                let glyphs = self.glyphs.place(run, scene.scale());
                *placed[piece].lock().unwrap_or_else(PoisonError::into_inner) = glyphs;
            }
        });
        for ((index, _), slot) in shadows.into_iter().zip(drawn) {
            if let Some(drawn) = slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
                prepared.insert(index, drawn);
            }
        }
        prepared.placed = runs
            .into_iter()
            .zip(placed)
            .map(|(index, slot)| (index, slot.into_inner().unwrap_or_else(PoisonError::into_inner)))
            .collect();
        for (index, by) in blurs.into_iter().rev() {
            if let Some(drawn) = self.draw_blur((items, index), canvas, by, &prepared) {
                prepared.insert(index, drawn);
            }
        }
        prepared
    }

    /// Makes the pixels of a sprite, if they are not made, and draws it apart
    /// if it is drawn so, moved by `apart`.
    fn prepare_sprite(
        &self,
        (posed, bounds): (&Posed, Bounds),
        apart: Option<(i32, i32)>,
        canvas: Bounds,
        workers: &dyn TileWorkers,
    ) -> Option<Drawn> {
        posed.sprite.make(posed.halvings(), self, workers);
        self.draw_sprite(posed, bounds, back(canvas, apart?))
    }

    /// Makes what a live scene among `items` needs, for what it shows now.
    fn prepare_live(
        &self,
        (items, needed): (&[Item], NeededLive),
        areas: &Areas,
        canvas: Bounds,
        workers: &dyn TileWorkers,
        prepared: &mut Prepared,
    ) {
        let NeededLive { index, by, apart, whole } = needed;
        let Item::Live(placed, bounds) = &items[index] else {
            unreachable!("`needed` lists live scenes' indexes")
        };
        let scene = placed.live.shown();
        let live = if let Some(at) = placed.moved() {
            let by = (by.0.saturating_add(at.0), by.1.saturating_add(at.1));
            let all = Areas { all: placed.pixels().shifted(by.0, by.1), each: Vec::new() };
            let areas = if whole { &all } else { areas };
            let own = self.prepare((&scene, by, apart), areas, canvas, workers);
            prepared.blends |= own.blends;
            Live::Moved { scene, prepared: own, by: at }
        } else {
            let sprite = Sprite::of(scene, placed.size);
            let posed =
                Posed { sprite, to_scene: placed.to_scene, factors: [256; 4], light: false };
            let apart = apart.then_some(by);
            if let Some(drawn) = self.prepare_sprite((&posed, *bounds), apart, canvas, workers) {
                prepared.insert(index, drawn);
            }
            Live::Posed(posed)
        };
        prepared.live.push((index, live));
    }

    /// Draws a sprite apart, as far as it lies in `canvas`.
    fn draw_sprite(&self, posed: &Posed, bounds: Bounds, canvas: Bounds) -> Option<Drawn> {
        let region = bounds.intersect(canvas);
        let (width, height) = region_size(region)?;
        let mut pixmap = Pixmap::new(width, height);
        if pixmap.data().is_empty() {
            return None;
        }
        let area = Bounds {
            x1: region.x0.saturating_add(width.into()),
            y1: region.y0.saturating_add(height.into()),
            ..region
        };
        let (pixels, _) = pixmap.data_as_u8_slice_mut().as_chunks_mut();
        sprites::lay((posed, bounds), area, (area, pixels), self.level);
        Some(Drawn { pixmap: Arc::new(pixmap), x: region.x0, y: region.y0 })
    }

    /// Draws a shadow, which is drawn moved by `by`, apart: its outline's
    /// coverage, blurred, in its color.
    fn draw_shadow(
        &self,
        shadow: &Shadow,
        bounds: Bounds,
        canvas: Bounds,
        by: (i32, i32),
    ) -> Option<Drawn> {
        let region = apart_region(bounds, back(canvas, by), shadow.sigma)?;
        let shown = region.shifted(by.0, by.1);
        let (width, height) = region_size(region)?;
        let mut context = RenderContext::new_with(width, height, self.settings());
        context.set_transform(translate(region.x0, region.y0));
        context.set_paint(PaintType::Solid(AlphaColor::<Srgb>::WHITE));
        fill_geometry(&mut context, &shadow.geometry);
        let mut pixmap = Pixmap::new(width, height);
        render(&mut context, &mut pixmap, &mut Resources::new());
        let mut coverage: Vec<u8> = pixmap.data().iter().map(|pixel| pixel.a).collect();
        effects::blur_coverage(&mut coverage, width, height, shadow.sigma, (shown.x0, shown.y0));
        effects::paint_coverage(
            &coverage,
            width,
            shadow.color,
            (shown.x0, shown.y0),
            pixmap.data_as_u8_slice_mut(),
        );
        Some(Drawn { pixmap: Arc::new(pixmap), x: region.x0, y: region.y0 })
    }

    /// Draws the blurred group that begins at `items[begin]`, and is drawn
    /// moved by `by`, apart.
    fn draw_blur(
        &self,
        (items, begin): (&[Item], usize),
        canvas: Bounds,
        by: (i32, i32),
        prepared: &Prepared,
    ) -> Option<Drawn> {
        let Item::Begin(group) = &items[begin] else { unreachable!("`needed` lists begins") };
        let GroupKind::Blur { sigma } = group.kind else { unreachable!("`needed` lists blurs") };
        let region = apart_region(group.bounds, back(canvas, by), sigma)?;
        let shown = region.shifted(by.0, by.1);
        let (width, height) = region_size(region)?;
        let mut context = RenderContext::new_with(width, height, self.settings());
        let mut resources = Resources::new();
        let mut pixmap = Pixmap::new(width, height);
        let all = Bounds { x0: 0, y0: 0, x1: width.into(), y1: height.into() };
        // One part alone is drawn where it is.
        let mut together = Vec::new();
        let pixels = (pixmap.data_as_u8_slice_mut(), vec![all], &mut together);
        let mut board =
            Board::new(&mut context, &mut resources, pixels, self.level, prepared.blends);
        board.place((region.x0, region.y0));
        Replay {
            items,
            prepared,
            areas: &Areas { all: region, each: Vec::new() },
            by: (0, 0),
            masks: MaskTools { tools: &mut None, settings: self.settings(), size: (width, height) },
            text: &mut TextTools::default(),
        }
        .replay(&mut board, begin + 1, group.end);
        board.finish();
        let shown = (shown.x0, shown.y0);
        effects::blur_pixels(pixmap.data_as_u8_slice_mut(), width, height, sigma, shown);
        Some(Drawn { pixmap: Arc::new(pixmap), x: region.x0, y: region.y0 })
    }
}

/// A context and pixels of a tile's size for drawing masks, made once.
struct MaskTools<'a> {
    tools: &'a mut Option<(RenderContext, Pixmap)>,
    settings: RenderSettings,
    size: (u16, u16),
}

impl MaskTools<'_> {
    /// The mask `fill` makes over the area whose top left is `origin`.
    fn mask(&mut self, fill: &Fill, origin: (i32, i32)) -> Mask {
        let (width, height) = self.size;
        let settings = self.settings;
        let (context, pixmap) = self.tools.get_or_insert_with(|| {
            (RenderContext::new_with(width, height, settings), Pixmap::new(width, height))
        });
        context.reset();
        context.set_transform(translate(origin.0, origin.1));
        draw_fill(context, fill);
        render(context, pixmap, &mut Resources::new());
        Mask::new_alpha(pixmap)
    }
}

/// What a context has begun and must end, innermost last.
enum Open {
    /// A clip to whole pixels, between which sprites are laid.
    Clip,
    /// Any other clip.
    Cut,
    Layer,
    /// What was drawn moved, by this much.
    Moved((i32, i32)),
    /// A part, which is drawn as it is.
    Part,
}

/// One context's replay of a range of a scene's items.
struct Replay<'a> {
    items: &'a [Item],
    prepared: &'a Prepared,
    /// The scene's pixels that are drawn: items that miss them are skipped.
    areas: &'a Areas,
    /// How far the items replayed now are drawn moved.
    by: (i32, i32),
    masks: MaskTools<'a>,
    text: &'a mut TextTools,
}

impl Replay<'_> {
    /// Draws what follows moved by `by` pixels more: the board's place among
    /// the items is as much the other way.
    fn moved(&mut self, board: &mut Board<'_>, by: (i32, i32)) {
        self.by = (self.by.0.saturating_add(by.0), self.by.1.saturating_add(by.1));
        board.place(back_from(board.origin(), by));
    }

    /// Draws `items[start..stop]` on `board`, which is placed among them.
    fn replay(&mut self, board: &mut Board<'_>, start: usize, stop: usize) {
        let items = self.items;
        let mut open = Vec::new();
        let mut index = start;
        while index < stop {
            let item = &items[index];
            index += 1;
            let bounds = item.bounds();
            let meets = self.areas.meet(bounds, self.by);
            if let Item::Begin(group) = item {
                if !meets || matches!(group.kind, GroupKind::Blur { .. }) {
                    if meets {
                        let drawn = self.prepared.drawn(index - 1);
                        board.draw(bounds, |context| draw_apart(context, drawn));
                    }
                    index = group.end + 1;
                    continue;
                }
                open.push(self.open(board, &group.kind));
                continue;
            }
            if let Item::End = item {
                match open.pop() {
                    Some(Open::Clip) => board.pop_clip(),
                    Some(Open::Cut) => board.end_group(RenderContext::pop_clip),
                    Some(Open::Layer) => board.end_group(RenderContext::pop_layer),
                    Some(Open::Moved((x, y))) => self.moved(board, (-x, -y)),
                    Some(Open::Part) => {}
                    None => unreachable!("every end in a replayed range has its begin there"),
                }
                continue;
            }
            if !meets {
                continue;
            }
            match item {
                Item::Fill(fill, _) => board.draw(bounds, |context| draw_fill(context, fill)),
                Item::Glyphs(run, _) => {
                    let (placed, origin) = (self.prepared.placed(index - 1), board.origin());
                    board.draw(bounds, |context| {
                        text::paint(context, run, bounds, placed, origin, self.text);
                    });
                }
                Item::Sprite(posed, _) if board.lays() => board.lay(posed, bounds),
                Item::Sprite(posed, _) if posed.light => {
                    let drawn = self.prepared.drawn(index - 1);
                    board.draw(bounds, |context| {
                        context.push_blend_layer(BlendMode::Screen.to_peniko());
                        draw_apart(context, drawn);
                        context.pop_layer();
                    });
                }
                Item::Live(placed, _) => match self.prepared.live(index - 1) {
                    Some(Live::Moved { scene, prepared, by }) => {
                        self.replay_live(board, placed, (scene, prepared), *by);
                    }
                    Some(Live::Posed(posed)) if board.lays() => board.lay(posed, bounds),
                    _ => {
                        let drawn = self.prepared.drawn(index - 1);
                        board.draw(bounds, |context| draw_apart(context, drawn));
                    }
                },
                Item::Shadow(..) | Item::Sprite(..) => {
                    let drawn = self.prepared.drawn(index - 1);
                    board.draw(bounds, |context| draw_apart(context, drawn));
                }
                Item::Begin(_) | Item::End => {}
            }
        }
        debug_assert!(open.is_empty(), "a replayed range ends every group it begins");
    }

    /// Draws what a live scene shows, moved by `by`, cut to its pixels.
    fn replay_live(
        &mut self,
        board: &mut Board<'_>,
        placed: &live::Placed,
        (scene, prepared): (&Scene, &Prepared),
        by: (i32, i32),
    ) {
        let items = scene.items();
        let mut own = Replay {
            items,
            prepared,
            areas: self.areas,
            by: self.by,
            masks: MaskTools { tools: &mut *self.masks.tools, ..self.masks },
            text: &mut *self.text,
        };
        own.moved(board, by);
        let Bounds { x0, y0, x1, y1 } = placed.pixels();
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(f64::from);
        board.push_clip(Rect::new(x0, y0, x1, y1));
        own.replay(board, 0, items.len());
        board.pop_clip();
        own.moved(board, (-by.0, -by.1));
    }

    /// Begins a group of `kind`, which is no blur.
    fn open(&mut self, board: &mut Board<'_>, kind: &GroupKind) -> Open {
        match kind {
            GroupKind::Clip(clip) if let Some(rect) = clip.whole_pixels() => {
                board.push_clip(rect);
                Open::Clip
            }
            GroupKind::Clip(clip) => {
                board.begin_group(|context| match clip {
                    Geometry::Rect(rect) => context.push_clip_rect(rect),
                    Geometry::Path(path) => context.push_clip_path(path),
                });
                Open::Cut
            }
            GroupKind::Layer { opacity, blend, mask } => {
                let mask = mask.as_ref().map(|fill| self.masks.mask(fill, board.origin()));
                let blend = Some(blend.to_peniko());
                board.begin_group(|context| {
                    context.push_layer(None, blend, Some(*opacity), mask, None);
                });
                Open::Layer
            }
            GroupKind::Moved { by } => {
                self.moved(board, *by);
                Open::Moved(*by)
            }
            GroupKind::Part { .. } => Open::Part,
            GroupKind::Blur { .. } => unreachable!("a blurred group is drawn apart"),
        }
    }
}

/// Fills an outline with a brush.
fn draw_fill(context: &mut RenderContext, fill: &Fill) {
    context.set_fill_rule(fill.rule);
    match &fill.brush {
        Brush::Solid(color) => {
            context.reset_paint_transform();
            context.set_paint(PaintType::Solid(*color));
        }
        Brush::Gradient(gradient, transform) => {
            context.set_paint_transform(*transform);
            context.set_paint(PaintType::Gradient(gradient.as_ref().clone()));
        }
        Brush::Image(image, transform) => {
            context.set_paint_transform(*transform);
            context.set_paint(PaintType::Image(image.clone()));
        }
    }
    fill_geometry(context, &fill.geometry);
}

fn fill_geometry(context: &mut RenderContext, geometry: &Geometry) {
    match geometry {
        Geometry::Rect(rect) => context.fill_rect(rect),
        Geometry::Path(path) => context.fill_path(path),
    }
}

/// Composites what was drawn apart, pixel for pixel, at its place.
fn draw_apart(context: &mut RenderContext, drawn: Option<&Drawn>) {
    if let Some(Drawn { pixmap, x, y }) = drawn {
        paint_pixels(context, pixmap, (*x, *y));
    }
}

/// Paints `pixmap`, pixel for pixel, with its top left at `at`.
fn paint_pixels(context: &mut RenderContext, pixmap: &Arc<Pixmap>, at: (i32, i32)) {
    let (x, y) = (f64::from(at.0), f64::from(at.1));
    let (width, height) = (f64::from(pixmap.width()), f64::from(pixmap.height()));
    let sampler = ImageSampler {
        x_extend: Extend::Pad,
        y_extend: Extend::Pad,
        quality: ImageQuality::Low,
        alpha: 1.0,
    };
    let image = Image { image: ImageSource::Pixmap(Arc::clone(pixmap)), sampler };
    context.set_fill_rule(vello_common::peniko::Fill::NonZero);
    context.set_paint_transform(Affine::translate((x, y)));
    context.set_paint(PaintType::Image(image));
    context.fill_rect(&Rect::new(x, y, x + width, y + height));
}

/// Draws a context's scene into `pixmap`, over transparent black, with the
/// 8-bit pipeline.
fn render(context: &mut RenderContext, pixmap: &mut Pixmap, resources: &mut Resources) {
    let settings = vello_cpu::RasterizerSettings {
        render_mode: RenderMode::OptimizeSpeed,
        ..Default::default()
    };
    context.render_with(pixmap.as_mut(), resources, settings);
}

/// A transform that brings the point `(x, y)` to the origin.
fn translate(x: i32, y: i32) -> Affine {
    Affine::translate((-f64::from(x), -f64::from(y)))
}

/// What a draw of `damage` draws of a target of `width` by `height` pixels:
/// each rectangle's part of each tile it touches, rounded out to whole
/// blocks, row of tiles by row of tiles. Two parts of a tile that are one
/// rectangle together, or that overlap by more than their joining adds, are
/// one.
fn parts_of(damage: &[PixelRect], width: u16, height: u16) -> Vec<Part> {
    let mut pieces: Vec<Part> = Vec::with_capacity(damage.len());
    for rect in damage.iter().filter(|rect| !rect.is_empty()) {
        let columns = spans(rect.x, rect.right(), width);
        for (top, bottom) in spans(rect.y, rect.bottom(), height) {
            for &(left, right) in &columns {
                let tile = (left / TILE * TILE, top / TILE * TILE);
                let area = PixelRect { x: left, y: top, width: right - left, height: bottom - top };
                pieces.push(Part { tile, area });
            }
        }
    }
    // Each tile's in turn, in the order they came.
    pieces.sort_by_key(|piece| (piece.tile.1, piece.tile.0));
    let mut parts: Vec<Part> = Vec::with_capacity(pieces.len());
    for pieces in pieces.chunk_by(|one, other| one.tile == other.tile) {
        let first = parts.len();
        for piece in pieces {
            let joined = parts[first..].iter_mut().find_map(|part| {
                let both = part.area.union(&piece.area);
                (both.area() <= part.area.area() + piece.area.area()).then_some((part, both))
            });
            match joined {
                Some((part, both)) => part.area = both,
                None => parts.push(*piece),
            }
        }
        parts[first..].sort_unstable_by_key(|part| (part.area.y, part.area.x));
    }
    parts
}

/// All the pixels that a draw of `damage` replaces in a target of `width` by
/// `height` pixels, which are more than those of `damage`.
pub(crate) fn replaced(damage: &[PixelRect], width: u16, height: u16) -> Vec<PixelRect> {
    parts_of(damage, width, height).iter().map(|part| part.area).collect()
}

/// The pixels from `start` to `end`, rounded out to whole blocks and cut to
/// `length`, along one axis: those in each tile, in turn.
fn spans(start: u16, end: u32, length: u16) -> Vec<(u16, u16)> {
    let end = end.next_multiple_of(BLOCK.into()).min(length.into());
    // At most `length`.
    let end = u16::try_from(end).unwrap_or(length);
    let mut spans = Vec::new();
    let mut at = start / BLOCK * BLOCK;
    while at < end {
        let next = (at / TILE * TILE).saturating_add(TILE).min(end);
        spans.push((at, next));
        at = next;
    }
    spans
}

/// Counts the draw of `parts`: each pixel of them, and the bytes of those
/// `stack` meets, which are copied into the target.
#[cfg(feature = "measure")]
fn count_drawn(parts: &[Part], stack: &[Piece<'_>]) {
    let bounds = stack::bounds_of_pieces(stack);
    let touched = bounds.iter().fold(Bounds::EMPTY, |all, piece| all.union(*piece));
    let (mut pixels, mut copied) = (0, 0);
    for part in parts {
        pixels += part.area.area();
        if part.bounds().meets(touched) {
            copied += part.area.area() * 4;
        }
    }
    crate::measure::drawn(pixels, copied);
}

/// Makes the pixels of `part` transparent in its band: the scene does not
/// touch them.
fn clear_part(part: &Part, band: &mut [u8], stride: usize) {
    rows_in(part, band, stride).for_each(|row| row.fill(0));
}

/// The bytes of each row of `part` in its band, from the top.
fn rows_in<'a>(
    part: &Part,
    band: &'a mut [u8],
    stride: usize,
) -> impl Iterator<Item = &'a mut [u8]> {
    let PixelRect { x, y, width, height } = part.area;
    let bytes = usize::from(x) * 4..(usize::from(x) + usize::from(width)) * 4;
    let rows = band.chunks_mut(stride).skip(usize::from(y - part.tile.1));
    rows.take(height.into()).map(move |row| &mut row[bytes.clone()])
}

/// `bounds` among items that are drawn moved by `by`.
fn back(bounds: Bounds, by: (i32, i32)) -> Bounds {
    bounds.shifted(by.0.saturating_neg(), by.1.saturating_neg())
}

/// The place `at` among items that are drawn moved by `by`.
fn back_from(at: (i32, i32), by: (i32, i32)) -> (i32, i32) {
    (at.0.saturating_sub(by.0), at.1.saturating_sub(by.1))
}

/// The pixels a draw needs of a scene, in the scene's own: what is between
/// two places that changed is not drawn, so nothing is made for it.
#[derive(Debug)]
struct Areas {
    /// The smallest rectangle that holds them all.
    all: Bounds,
    /// Each of them, or none where they fill `all`.
    each: Vec<Bounds>,
}

impl Areas {
    /// What `parts` draw of the pixels `shown`, each as `shift` brings it
    /// into the scene.
    fn of(parts: &[Part], shown: Bounds, shift: impl Fn(Bounds) -> Bounds) -> Areas {
        let of_part = |part: &Part| part.bounds().intersect(shown);
        let drawn = parts.iter().map(of_part).filter(|area| !area.is_empty());
        let mut each: Vec<Bounds> = drawn.map(shift).collect();
        let all = each.iter().fold(Bounds::EMPTY, |all, area| all.union(*area));
        let pixels = |area: &Bounds| u64::from(area.width()) * u64::from(area.height());
        if each.iter().map(pixels).sum::<u64>() >= pixels(&all) {
            each.clear();
        }
        Areas { all, each }
    }

    /// Whether something at `bounds`, drawn moved by `by`, touches one.
    fn meet(&self, bounds: Bounds, by: (i32, i32)) -> bool {
        let touches = |area: &Bounds| bounds.meets(back(*area, by));
        touches(&self.all) && (self.each.is_empty() || self.each.iter().any(touches))
    }
}

/// What the pixels drawn need made before the tiles, by index in drawing
/// order: the shadows and blurs each with how far it is drawn moved.
#[derive(Debug, Default)]
struct Needed {
    shadows: Vec<(usize, (i32, i32))>,
    blurs: Vec<(usize, (i32, i32))>,
    runs: Vec<usize>,
    /// Each with how far it is drawn moved, if it is drawn apart: inside what
    /// the context draws as one, nothing goes straight onto the pixels.
    sprites: Vec<(usize, Option<(i32, i32)>)>,
    live: Vec<NeededLive>,
    /// Whether something blends with what is beneath it, other than by
    /// covering it: a sprite that is light does so itself unless it is drawn
    /// apart.
    blends: bool,
}

/// A live scene that is needed.
#[derive(Clone, Copy, Debug)]
struct NeededLive {
    index: usize,
    /// How far it is drawn moved.
    by: (i32, i32),
    /// Whether what it shows is drawn as sprites in a faded group are.
    apart: bool,
    /// Whether all of it is needed, as in a blurred group.
    whole: bool,
}

/// The shadows, blurred groups, glyph runs, sprites and live scenes whose pixels `areas`
/// need: those that meet one, and those inside a needed blurred group, which
/// is drawn whole. The items are drawn moved by `by`, and `apart` tells that
/// they are all in a faded group.
fn needed((items, mut by, mut apart): (&[Item], (i32, i32), bool), areas: &Areas) -> Needed {
    let mut needed = Needed::default();
    // The ends of the groups the walk is inside whose sprites are drawn
    // another way than those around them, and which way that was.
    let mut ways: Vec<(usize, bool)> = Vec::new();
    // The ends of the needed blurred groups the walk is inside, and of the
    // moved ones, each with how far what is around it is moved.
    let mut inside: Vec<usize> = Vec::new();
    let mut moved: Vec<(usize, (i32, i32))> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        while inside.last().is_some_and(|&end| index > end) {
            inside.pop();
        }
        while let Some((_, around)) = moved.pop_if(|(end, _)| index > *end) {
            by = around;
        }
        while let Some((_, around)) = ways.pop_if(|(end, _)| index > *end) {
            apart = around;
        }
        let wanted = !inside.is_empty() || areas.meet(item.bounds(), by);
        match item {
            Item::Shadow(..) if wanted => needed.shadows.push((index, by)),
            Item::Glyphs(..) if wanted => needed.runs.push(index),
            Item::Sprite(posed, _) if wanted => {
                needed.sprites.push((index, apart.then_some(by)));
                needed.blends |= apart && posed.light;
            }
            Item::Live(..) if wanted => {
                needed.live.push(NeededLive { index, by, apart, whole: !inside.is_empty() });
            }
            Item::Begin(group) => match &group.kind {
                GroupKind::Blur { .. } if wanted => {
                    needed.blurs.push((index, by));
                    inside.push(group.end);
                    // It is drawn on pixels of its own.
                    ways.push((group.end, apart));
                    apart = false;
                }
                GroupKind::Moved { by: (x, y) } => {
                    moved.push((group.end, by));
                    by = (by.0.saturating_add(*x), by.1.saturating_add(*y));
                }
                GroupKind::Layer { blend, .. } => {
                    needed.blends |= wanted && *blend != BlendMode::Normal;
                    ways.push((group.end, apart));
                    apart = true;
                }
                GroupKind::Clip(clip) if clip.whole_pixels().is_none() => {
                    ways.push((group.end, apart));
                    apart = true;
                }
                _ => {}
            },
            _ => {}
        }
    }
    needed
}

/// Where an effect reaching `sigma`'s three deviations is drawn apart:
/// its bounds, cut to the target grown by that reach, since pixels
/// farther out change no pixel of the target. `None` if that is empty.
fn apart_region(bounds: Bounds, canvas: Bounds, sigma: f64) -> Option<Bounds> {
    let region = bounds.intersect(canvas.grown(crate::scene::reach(sigma)));
    (!region.is_empty()).then_some(region)
}

/// A region's size as a context's, each side rounded up to a multiple of
/// four so the fine stage's strips fit it whole, or `None` if it is too
/// large for one.
fn region_size(region: Bounds) -> Option<(u16, u16)> {
    let side = |length: u32| u16::try_from(length.checked_add(3)? / 4 * 4).ok();
    Some((side(region.width())?, side(region.height())?))
}

#[cfg(test)]
mod tests;
