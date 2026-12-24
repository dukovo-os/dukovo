// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing a scene in tiles of one fixed grid.
//!
//! A target is cut into square tiles of [`TILE`] pixels, anchored at its
//! top left. Each tile is drawn by a single-threaded vello_cpu context of
//! the tile's size, translated by the tile's place, so a tile's pixels
//! depend only on the scene and on where the tile is: whichever thread
//! draws it, and however many draw, the bytes are the same (sections 36.3
//! and 38.4). Damage rounds out to whole tiles. Small damage is drawn by
//! the calling thread alone; larger damage goes to [`TileWorkers`], which
//! DukUI implements over its CPU pool.
//!
//! Shadows and blurred groups need pixels beyond a tile, so they are drawn
//! first, each apart at its own size, and composited by each tile they
//! touch as pictures. Glyph runs are placed first too, their glyphs
//! rasterized into the shared glyph cache once, and each tile paints the
//! part of a run it holds from that coverage (`text`).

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
use crate::scene::{Bounds, Brush, Fill, Geometry, GroupKind, Item, Scene, Shadow};

mod stack;
mod text;

pub use stack::{Content, Picture, Piece};

use text::TextTools;

/// The width and height of a tile in pixels: a multiple of vello_cpu's
/// tiles of four, so a tile's strips align with the target's.
pub const TILE: u16 = 256;

/// Damage covering at most this many tiles is drawn on the calling thread
/// alone, where handing it out would cost more than it saves. The speed
/// gate tunes it.
const CALLING_THREAD_TILES: usize = 4;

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

/// A shadow or a blurred group, drawn apart: its pixels and where they go.
#[derive(Clone, Debug)]
struct Drawn {
    pixmap: Arc<Pixmap>,
    x: i32,
    y: i32,
}

/// What a frame's tiles share, made before any of them: the shadows and
/// blurred groups drawn apart, and the glyph runs placed, by the index of
/// their item, in order.
#[derive(Debug, Default)]
struct Prepared {
    drawn: Vec<(usize, Drawn)>,
    placed: Vec<(usize, Vec<Placed>)>,
}

impl Prepared {
    fn drawn(&self, index: usize) -> Option<&Drawn> {
        find(&self.drawn, index)
    }

    fn placed(&self, index: usize) -> &[Placed] {
        find(&self.placed, index).map_or(&[], Vec::as_slice)
    }

    fn insert(&mut self, index: usize, drawn: Drawn) {
        let at = self.drawn.partition_point(|(other, _)| *other < index);
        self.drawn.insert(at, (index, drawn));
    }
}

/// The value kept for `index` in a list sorted by index.
fn find<T>(list: &[(usize, T)], index: usize) -> Option<&T> {
    list.binary_search_by_key(&index, |(at, _)| *at).ok().map(|found| &list[found].1)
}

/// What one thread draws a tile with, kept between frames.
#[derive(Debug)]
struct Tools {
    context: RenderContext,
    pixmap: Pixmap,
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

    /// Draws `scene` into `target` over the tiles `damage` touches (all of
    /// them where it is `None`), replacing those tiles' pixels.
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
    /// the tiles the rectangles of `damage` touch, replacing those tiles'
    /// pixels.
    pub fn draw_stack(
        &self,
        stack: &[Piece<'_>],
        target: &mut Pixels<'_>,
        damage: &[PixelRect],
        workers: &dyn TileWorkers,
    ) {
        let (width, height) = (target.width, target.height);
        let mut tiles: Vec<(u16, u16)> =
            damage.iter().flat_map(|rect| tiles_in(*rect, width, height)).collect();
        tiles.sort_unstable_by_key(|&(x, y)| (y, x));
        tiles.dedup();
        if tiles.is_empty() {
            return;
        }
        let workers: &dyn TileWorkers =
            if tiles.len() <= CALLING_THREAD_TILES { &CallingThread } else { workers };
        let area = tiles.iter().fold(Bounds::EMPTY, |all, &(x, y)| all.union(tile_bounds(x, y)));
        let canvas = Bounds { x0: 0, y0: 0, x1: i32::from(width), y1: i32::from(height) };
        let prepared: Vec<Prepared> = stack
            .iter()
            .map(|piece| match piece.content {
                Content::Scene { scene, at } => {
                    let shift = |bounds: Bounds| bounds.shifted(-at.0, -at.1);
                    self.prepare(scene, shift(area.intersect(canvas)), shift(canvas), workers)
                }
                Content::Picture { .. } | Content::Group { .. } => Prepared::default(),
            })
            .collect();
        let bounds = stack::bounds_of_pieces(stack);
        let touched = bounds.iter().fold(Bounds::EMPTY, |all, piece| all.union(*piece));

        let (stride, order) = (target.stride, target.order);
        let band_bytes = stride.saturating_mul(usize::from(TILE));
        let bands: Vec<Mutex<&mut [u8]>> =
            target.data.chunks_mut(band_bytes).map(Mutex::new).collect();
        workers.run(tiles.len(), &|piece| {
            let (x, y) = tiles[piece];
            let rows = TILE.min(height - y);
            let columns = TILE.min(width - x);
            if !tile_bounds(x, y).meets(touched) {
                let mut band =
                    bands[usize::from(y / TILE)].lock().unwrap_or_else(PoisonError::into_inner);
                clear_tile(&mut band, stride, x, columns, rows);
                return;
            }
            let mut tools = self.take();
            self.draw_tile((stack, &prepared, &bounds), x, y, &mut tools);
            let mut band =
                bands[usize::from(y / TILE)].lock().unwrap_or_else(PoisonError::into_inner);
            copy_tile(&tools.pixmap, &mut band, stride, (x, columns, rows), order);
            drop(band);
            self.give_back(tools);
        });
    }

    /// Takes a spare tile context, or makes one.
    fn take(&self) -> Tools {
        let spare = self.spare.lock().unwrap_or_else(PoisonError::into_inner).pop();
        spare.unwrap_or_else(|| Tools {
            context: RenderContext::new_with(TILE, TILE, self.settings()),
            pixmap: Pixmap::new(TILE, TILE),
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

    /// Draws the tile whose top left is at (`x`, `y`) into `tools.pixmap`:
    /// each piece of `stack` that meets it, with what `prepared` holds
    /// for it.
    fn draw_tile(
        &self,
        (stack, prepared, bounds): (&[Piece<'_>], &[Prepared], &[Bounds]),
        x: u16,
        y: u16,
        tools: &mut Tools,
    ) {
        let Tools { context, pixmap, resources, mask, text } = tools;
        let tile = tile_bounds(x, y);
        let origin = (i32::from(x), i32::from(y));
        // The groups open in the tile, each with the piece it ends before.
        let mut groups: Vec<(usize, stack::Opened)> = Vec::new();
        let mut at = 0;
        while at < stack.len() {
            while let Some((_, opened)) = groups.pop_if(|(end, _)| *end <= at) {
                stack::close(context, opened);
            }
            let (piece, prepared) = (&stack[at], &prepared[at]);
            if let Content::Group { members } = piece.content {
                let end = (at + 1 + members).min(stack.len());
                if bounds[at].meets(tile) {
                    groups.push((end, stack::open(context, piece, origin)));
                    at += 1;
                } else {
                    at = end;
                }
                continue;
            }
            at += 1;
            if !bounds[at - 1].meets(tile) {
                continue;
            }
            let opened = stack::open(context, piece, origin);
            match piece.content {
                Content::Scene { scene, at } => {
                    let items = scene.items();
                    Replay {
                        items,
                        prepared,
                        origin: (origin.0 - at.0, origin.1 - at.1),
                        area: tile.shifted(-at.0, -at.1),
                        masks: MaskTools {
                            tools: &mut *mask,
                            settings: self.settings(),
                            size: (TILE, TILE),
                        },
                        text: &mut *text,
                    }
                    .replay(context, 0, items.len());
                }
                Content::Picture { picture, transform } => {
                    stack::paint_picture(context, picture, transform, origin);
                }
                Content::Group { .. } => {}
            }
            stack::close(context, opened);
        }
        while let Some((_, opened)) = groups.pop() {
            stack::close(context, opened);
        }
        render(context, pixmap, resources);
        // Reset now rather than at the next tile, so that a spare context
        // holds no picture it drew: a layer draws into its picture again,
        // and gives its memory to the pool, only while nothing else holds it.
        context.reset();
    }

    /// Makes what the pixels of `area` need before any tile: glyph runs
    /// placed and shadows drawn apart, all at once on `workers`, then
    /// blurred groups drawn apart from the innermost, since a group draws
    /// what is inside it.
    fn prepare(
        &self,
        scene: &Scene,
        area: Bounds,
        canvas: Bounds,
        workers: &dyn TileWorkers,
    ) -> Prepared {
        let items = scene.items();
        let Needed { shadows, blurs, runs } = needed(items, area);
        let mut prepared = Prepared::default();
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
        let origin = (region.x0, region.y0);
        Replay {
            items,
            prepared,
            origin,
            area: region,
            masks: MaskTools { tools: &mut None, settings: self.settings(), size: (width, height) },
            text: &mut TextTools::default(),
        }
        .replay(&mut context, begin + 1, group.end);
        let mut pixmap = Pixmap::new(width, height);
        render(&mut context, &mut pixmap, &mut Resources::new());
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
    Clip,
    Layer,
    /// What was drawn moved, by this much.
    Moved((i32, i32)),
}

/// One context's replay of a range of a scene's items.
struct Replay<'a> {
    items: &'a [Item],
    prepared: &'a Prepared,
    /// The context's top left, in the scene's pixels.
    origin: (i32, i32),
    /// The scene's pixels the context holds: items that miss them are
    /// skipped.
    area: Bounds,
    masks: MaskTools<'a>,
    text: &'a mut TextTools,
}

impl Replay<'_> {
    /// Draws what follows moved by `by` pixels more: the context's place
    /// among the items is as much the other way.
    fn moved(&mut self, context: &mut RenderContext, by: (i32, i32)) {
        self.origin = (self.origin.0.saturating_sub(by.0), self.origin.1.saturating_sub(by.1));
        self.area = back(self.area, by);
        context.set_transform(translate(self.origin.0, self.origin.1));
    }

    /// Draws `items[start..stop]` into `context`.
    fn replay(&mut self, context: &mut RenderContext, start: usize, stop: usize) {
        let items = self.items;
        self.moved(context, (0, 0));
        let mut open = Vec::new();
        let mut index = start;
        while index < stop {
            let item = &items[index];
            index += 1;
            let (area, origin) = (self.area, self.origin);
            match item {
                Item::Fill(fill, bounds) => {
                    if bounds.meets(area) {
                        draw_fill(context, fill);
                    }
                }
                Item::Glyphs(run, bounds) => {
                    if bounds.meets(area) {
                        let placed = self.prepared.placed(index - 1);
                        text::paint(context, run, *bounds, placed, origin, self.text);
                    }
                }
                Item::Shadow(_, bounds) => {
                    if bounds.meets(area) {
                        draw_apart(context, self.prepared.drawn(index - 1));
                    }
                }
                Item::Begin(group) => {
                    if !group.bounds.meets(area) {
                        index = group.end + 1;
                        continue;
                    }
                    match &group.kind {
                        GroupKind::Clip(Geometry::Rect(rect)) => {
                            context.push_clip_rect(rect);
                            open.push(Open::Clip);
                        }
                        GroupKind::Clip(Geometry::Path(path)) => {
                            context.push_clip_path(path);
                            open.push(Open::Clip);
                        }
                        GroupKind::Layer { opacity, blend, mask } => {
                            let mask = mask.as_ref().map(|fill| self.masks.mask(fill, origin));
                            context.push_layer(
                                None,
                                Some(blend.to_peniko()),
                                Some(*opacity),
                                mask,
                                None,
                            );
                            open.push(Open::Layer);
                        }
                        GroupKind::Blur { .. } => {
                            draw_apart(context, self.prepared.drawn(index - 1));
                            index = group.end + 1;
                        }
                        GroupKind::Moved { by } => {
                            self.moved(context, *by);
                            open.push(Open::Moved(*by));
                        }
                    }
                }
                Item::End => match open.pop() {
                    Some(Open::Clip) => context.pop_clip(),
                    Some(Open::Layer) => context.pop_layer(),
                    Some(Open::Moved((x, y))) => self.moved(context, (-x, -y)),
                    None => unreachable!("every end in a replayed range has its begin there"),
                },
            }
        }
        debug_assert!(open.is_empty(), "a replayed range ends every group it begins");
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
    let Some(drawn) = drawn else { return };
    let (x, y) = (f64::from(drawn.x), f64::from(drawn.y));
    let (width, height) = (f64::from(drawn.pixmap.width()), f64::from(drawn.pixmap.height()));
    let sampler = ImageSampler {
        x_extend: Extend::Pad,
        y_extend: Extend::Pad,
        quality: ImageQuality::Low,
        alpha: 1.0,
    };
    let image = Image { image: ImageSource::Pixmap(Arc::clone(&drawn.pixmap)), sampler };
    context.set_fill_rule(vello_common::peniko::Fill::NonZero);
    context.set_paint_transform(Affine::translate((x, y)));
    context.set_paint(PaintType::Image(image));
    context.fill_rect(&Rect::new(x, y, x + width, y + height));
}

/// Draws a context's scene into `pixmap`, over transparent black.
fn render(context: &mut RenderContext, pixmap: &mut Pixmap, resources: &mut Resources) {
    let settings = vello_cpu::RasterizerSettings {
        render_mode: RenderMode::OptimizeSpeed,
        ..Default::default()
    };
    context.render_with(&mut *pixmap, resources, settings);
}

/// A transform that brings the point `(x, y)` to the origin.
fn translate(x: i32, y: i32) -> Affine {
    Affine::translate((-f64::from(x), -f64::from(y)))
}

/// The pixels of the tile whose top left is at (`x`, `y`).
fn tile_bounds(x: u16, y: u16) -> Bounds {
    let (x, y) = (i32::from(x), i32::from(y));
    let size = i32::from(TILE);
    Bounds { x0: x, y0: y, x1: x + size, y1: y + size }
}

/// The top left corners of the tiles that `damage` touches, row by row.
fn tiles_in(damage: PixelRect, width: u16, height: u16) -> Vec<(u16, u16)> {
    let right = u32::from(damage.x) + u32::from(damage.width);
    let bottom = u32::from(damage.y) + u32::from(damage.height);
    let (right, bottom) = (right.min(u32::from(width)), bottom.min(u32::from(height)));
    let tile = u32::from(TILE);
    let first = |at: u16| u32::from(at) / tile * tile;
    let mut tiles = Vec::new();
    let mut y = first(damage.y);
    while y < bottom {
        let mut x = first(damage.x);
        while x < right {
            // Below `width` and `height`, which are u16s.
            tiles.push((
                u16::try_from(x).expect("inside the target"),
                u16::try_from(y).expect("inside the target"),
            ));
            x += tile;
        }
        y += tile;
    }
    tiles
}

/// Copies `columns` by `rows` pixels of a tile into its band, which
/// starts at the tile's top row, at column `x`, in `order`. Only here are
/// red and blue swapped, after everything that draws in the renderer's
/// order, LCD text's stripes included.
fn copy_tile(
    pixmap: &Pixmap,
    band: &mut [u8],
    stride: usize,
    (x, columns, rows): (u16, u16, u16),
    order: Order,
) {
    let (columns, rows) = (usize::from(columns) * 4, usize::from(rows));
    let tile_row = usize::from(TILE) * 4;
    let source = pixmap.data_as_u8_slice();
    for row in 0..rows {
        let start = row * stride + usize::from(x) * 4;
        let (to, from) = (&mut band[start..start + columns], &source[row * tile_row..][..columns]);
        match order {
            Order::Rgba => to.copy_from_slice(from),
            Order::Bgra => {
                for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0)
                {
                    *to = [from[2], from[1], from[0], from[3]];
                }
            }
        }
    }
}

/// Makes `columns` by `rows` pixels of a band transparent, from column `x`
/// of its top row: a tile the scene does not touch.
fn clear_tile(band: &mut [u8], stride: usize, x: u16, columns: u16, rows: u16) {
    let columns = usize::from(columns) * 4;
    for row in 0..usize::from(rows) {
        let start = row * stride + usize::from(x) * 4;
        band[start..start + columns].fill(0);
    }
}

/// `bounds` among items that are drawn moved by `by`.
fn back(bounds: Bounds, by: (i32, i32)) -> Bounds {
    bounds.shifted(by.0.saturating_neg(), by.1.saturating_neg())
}

/// What `area`'s pixels need made before the tiles, by index in drawing
/// order: the shadows and blurs each with how far it is drawn moved.
#[derive(Debug, Default)]
struct Needed {
    shadows: Vec<(usize, (i32, i32))>,
    blurs: Vec<(usize, (i32, i32))>,
    runs: Vec<usize>,
}

/// The shadows, blurred groups and glyph runs whose pixels `area` needs:
/// those that meet it, and those inside a needed blurred group, which is
/// drawn whole.
fn needed(items: &[Item], area: Bounds) -> Needed {
    let mut needed = Needed::default();
    // The ends of the needed blurred groups the walk is inside, and of the
    // moved ones, each with how far what is around it is moved.
    let mut inside: Vec<usize> = Vec::new();
    let mut moved: Vec<(usize, (i32, i32))> = Vec::new();
    let mut by = (0, 0);
    for (index, item) in items.iter().enumerate() {
        while inside.last().is_some_and(|&end| index > end) {
            inside.pop();
        }
        while let Some((_, around)) = moved.pop_if(|(end, _)| index > *end) {
            by = around;
        }
        let wanted = !inside.is_empty() || item.bounds().meets(back(area, by));
        match item {
            Item::Shadow(..) if wanted => needed.shadows.push((index, by)),
            Item::Glyphs(..) if wanted => needed.runs.push(index),
            Item::Begin(group) => match group.kind {
                GroupKind::Blur { .. } if wanted => {
                    needed.blurs.push((index, by));
                    inside.push(group.end);
                }
                GroupKind::Moved { by: (x, y) } => {
                    moved.push((group.end, by));
                    by = (by.0.saturating_add(x), by.1.saturating_add(y));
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
