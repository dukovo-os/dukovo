// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's frames: its base drawn straight into its buffer and its
//! layers over it, each from its own pixels (section 35.4).
//!
//! The render thread keeps one [`Composer`] for each window. At each frame
//! it applies the UI thread's changes, [samples](Composer::sample) every
//! motion at the frame's predicted presentation time, which gives the
//! frame's damage, and [draws](Composer::draw) that damage into the
//! buffer. A layer moved by whole pixels lands as its pixels are; one
//! scaled or turned is sampled bilinearly. A layer whose pixels are not
//! made yet, as during a resize, draws straight from its scene, which
//! gives the same pixels.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use crate::damage::Damage;
use crate::geometry::{Point, Transform, Vector};
use crate::layer::{Change, Layer, LayerId, Pool, Property, Ring, rows_within, wanted};
use crate::scene::Scene;
use crate::tiles::{Content, Piece, PixelRect, Pixels, Renderer, TileWorkers};

/// The most layers deep one sits in others; one deeper is not drawn.
const MOST_DEPTH: usize = 16;

/// How a frame draws its layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Each layer from its own pixels, made now where they are missing.
    Layers {
        /// Whether a scroll layer's rows beyond its view are drawn too,
        /// which a jump, a drag of the scroll bar's thumb and a page's
        /// first frame leave for later.
        bands: bool,
    },
    /// Straight into the buffer, as during a resize: no layer's pixels are
    /// made, save those of a layer scaled or turned, and a layer without
    /// them draws from its scene.
    Flat,
}

/// What sampling a frame found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sampled {
    /// The window's pixels the frame changes.
    pub damage: Damage,
    /// Whether every motion has arrived, so that no frame is due until the
    /// UI thread sends one.
    pub settled: bool,
    /// The content rows each scroll layer wants that its scene lacks, for
    /// the UI thread to record.
    pub wants: Vec<(LayerId, Range<u32>)>,
}

/// Where a layer shows in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    /// From its pixels, a scroll layer's view's, to the window's.
    transform: Transform,
    /// How far `transform` moves, where it moves by whole pixels alone.
    whole: Option<(i32, i32)>,
    /// How much of it shows.
    opacity: f32,
    /// The window's pixels it may cover.
    clip: PixelRect,
    /// A scroll layer's offset, in whole rows.
    scroll: i64,
}

impl Placed {
    /// Whether it shows at all.
    fn shows(&self) -> bool {
        !self.clip.is_empty() && self.opacity > 0.0
    }
}

/// A window's base and layers, composed into its frames.
#[derive(Debug)]
pub struct Composer {
    size: (u16, u16),
    base: Arc<Scene>,
    layers: BTreeMap<LayerId, Layer>,
    order: Vec<LayerId>,
    pool: Pool,
    /// The rows beyond a scroll layer's view drawn ahead of need.
    reach: u32,
    /// Damage from changes since the last sample.
    pending: Damage,
    /// Where each layer showed at the last sample.
    placed: BTreeMap<LayerId, Placed>,
}

impl Composer {
    /// A window of `width` by `height` pixels drawing `base`, with no
    /// layers; its first frame draws all of it. Its scroll layers keep
    /// `reach` rows beyond their views, a screen's height.
    #[must_use]
    pub fn new(width: u16, height: u16, base: Arc<Scene>, reach: u32) -> Self {
        let mut pool = Pool::default();
        pool.bound_to_window(width, height);
        Self {
            size: (width, height),
            base,
            layers: BTreeMap::new(),
            order: Vec::new(),
            pool,
            reach,
            pending: Damage::all(width, height),
            placed: BTreeMap::new(),
        }
    }

    /// Its size in pixels.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// It becomes `width` by `height` pixels; its next frame draws all of
    /// it.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width, height);
        self.pending = Damage::all(width, height);
        self.pool.bound_to_window(width, height);
    }

    /// Its scroll layers keep `reach` rows beyond their views.
    pub fn set_reach(&mut self, reach: u32) {
        self.reach = reach;
    }

    /// Its base becomes `base`, changed where `changed` says or all over.
    pub fn set_base(&mut self, base: Arc<Scene>, changed: Option<&Damage>) {
        self.base = base;
        match changed {
            Some(changed) => self.pending.join(changed),
            None => self.pending = Damage::all(self.size.0, self.size.1),
        }
    }

    /// Applies a change from the UI thread for the frame presented at
    /// `time`, from which a new motion starts.
    pub fn apply(&mut self, change: Change, time: u64) {
        match change {
            Change::Set { layer: id, spec, changed } => {
                if let Some(layer) = self.layers.get_mut(&id) {
                    if spec.size != layer.spec.size {
                        for picture in layer.take_pixels().into_iter().flatten() {
                            self.pool.give(picture);
                        }
                    }
                    layer.set(spec, changed);
                } else {
                    self.layers.insert(id, Layer::new(spec));
                    if !self.order.contains(&id) {
                        self.order.push(id);
                    }
                }
            }
            Change::Remove(id) => {
                if let Some(mut layer) = self.layers.remove(&id) {
                    for picture in layer.take_pixels().into_iter().flatten() {
                        self.pool.give(picture);
                    }
                }
                self.order.retain(|kept| *kept != id);
            }
            Change::Animate { layer, property, motion, target, velocity } => {
                if let Some(layer) = self.layers.get_mut(&layer) {
                    layer.animate(property, (motion, target, velocity), time);
                }
            }
            Change::Jump { layer, property, value } => {
                if let Some(layer) = self.layers.get_mut(&layer) {
                    layer.jump(property, value);
                }
            }
            Change::Order(order) => {
                if order != self.order {
                    for placed in self.placed.values() {
                        self.pending.add(placed.clip);
                    }
                    self.order = order;
                }
            }
        }
    }

    /// Samples every motion at `time`, the predicted presentation time of
    /// the frame about to be drawn, and places every layer there: what
    /// the frame changes, whether anything still moves, and what rows
    /// scroll layers want. The frame that follows draws that damage.
    pub fn sample(&mut self, time: u64) -> Sampled {
        let mut settled = true;
        for layer in self.layers.values_mut() {
            settled &= layer.sample(time);
        }
        let mut damage = std::mem::take(&mut self.pending);
        let placed: BTreeMap<LayerId, Placed> =
            self.order.iter().filter_map(|&id| Some((id, self.place(id, 0)?))).collect();
        for (id, was) in &self.placed {
            if !placed.contains_key(id) {
                damage.add(was.clip);
            }
        }
        let mut wants = Vec::new();
        for (id, now) in &placed {
            let layer = &self.layers[id];
            match self.placed.get(id) {
                Some(was) if was == now && !layer.all_changed => {
                    damage.join(&changed_in_window(layer, now));
                }
                Some(was) => {
                    damage.add(was.clip);
                    damage.add(now.clip);
                }
                None => damage.add(now.clip),
            }
            if let Some(scrolling) = &layer.spec.scrolling {
                let view = i64::from(layer.spec.size.1);
                let reach = i64::from(self.reach);
                let rows =
                    rows_within(now.scroll - reach, now.scroll + view + reach, scrolling.length);
                let recorded = &scrolling.recorded;
                if rows.start < recorded.start || rows.end > recorded.end {
                    wants.push((*id, rows));
                }
            }
        }
        for layer in self.layers.values_mut() {
            layer.changed.clear();
            layer.all_changed = false;
        }
        self.placed = placed;
        let damage = damage.within(PixelRect::sized(self.size.0, self.size.1));
        Sampled { damage, settled, wants }
    }

    /// Draws the frame last sampled into `target`, over the tiles `damage`
    /// touches, its layers as `mode` says.
    pub fn draw(
        &mut self,
        renderer: &Renderer,
        target: &mut Pixels<'_>,
        damage: &Damage,
        mode: Mode,
        workers: &dyn TileWorkers,
    ) {
        for id in &self.order {
            let (Some(layer), Some(placed)) = (self.layers.get_mut(id), self.placed.get(id)) else {
                continue;
            };
            if placed.shows() {
                let tools = Tools { renderer, workers, pool: &mut self.pool, reach: self.reach };
                make(layer, placed, mode, tools);
            }
        }
        let base = Content::Scene { scene: &self.base, at: (0, 0) };
        let mut stack = vec![Piece { content: base, clip: None, opacity: 1.0 }];
        for id in &self.order {
            if let (Some(layer), Some(placed)) = (self.layers.get(id), self.placed.get(id))
                && placed.shows()
            {
                pieces(layer, placed, &mut stack);
            }
        }
        renderer.draw_stack(&stack, target, damage.rects(), workers);
    }

    /// Makes the pixels of the first layer that shows without them, or
    /// else draws the rows beyond one scroll layer's view, as the render
    /// thread does between frames once a resize or a first frame has
    /// drawn without them. Returns whether any such work is left.
    pub fn make_next(&mut self, renderer: &Renderer, workers: &dyn TileWorkers) -> bool {
        let mut left = self.order.iter().filter(|id| self.lacks(**id)).copied();
        let Some(id) = left.next() else { return false };
        let more = left.next().is_some();
        if let (Some(layer), Some(placed)) = (self.layers.get_mut(&id), self.placed.get(&id)) {
            let tools = Tools { renderer, workers, pool: &mut self.pool, reach: self.reach };
            make(layer, placed, Mode::Layers { bands: true }, tools);
        }
        more || self.order.iter().any(|id| self.lacks(*id))
    }

    /// Gives the memory of every layer's pixels to the pool, as a resize
    /// starts: until it ends, layers draw straight from their scenes.
    pub fn flatten(&mut self) {
        for layer in self.layers.values_mut() {
            for picture in layer.take_pixels().into_iter().flatten() {
                self.pool.give(picture);
            }
        }
    }

    /// Gives the memory of every layer's pixels, and the pool's, back to
    /// the system, as a window hidden for 30 seconds does and a window does
    /// when memory is low.
    pub fn trim(&mut self) {
        for layer in self.layers.values_mut() {
            drop(layer.take_pixels());
        }
        self.pool.free();
    }

    /// Readies the pool with one layer's memory of the window's size, as a
    /// window's first idle moment does.
    pub fn fill_pool(&mut self) {
        self.pool.fill(self.size.0, self.size.1);
    }

    /// The layers whose pixels are made.
    #[must_use]
    pub fn made(&self) -> usize {
        let made = |layer: &Layer| layer.picture.is_some() || layer.ring.is_some();
        self.layers.values().filter(|layer| made(layer)).count()
    }

    /// The bytes its layers' pixels and its pool hold.
    #[must_use]
    pub fn bytes(&self) -> usize {
        let layers: usize = self
            .layers
            .values()
            .flat_map(|layer| layer.picture.iter().chain(layer.ring.iter().map(Ring::picture)))
            .map(crate::tiles::Picture::capacity)
            .sum();
        layers + self.pool.bytes()
    }

    /// Whether the layer shows without its pixels, or as a scroll layer
    /// without the rows beyond its view that its scene has.
    fn lacks(&self, id: LayerId) -> bool {
        let (Some(layer), Some(placed)) = (self.layers.get(&id), self.placed.get(&id)) else {
            return false;
        };
        if !placed.shows() {
            return false;
        }
        let Some(scrolling) = &layer.spec.scrolling else { return layer.picture.is_none() };
        let Some(ring) = &layer.ring else { return true };
        let view = u32::from(layer.spec.size.1);
        let bands = wanted(placed.scroll, view, self.reach, scrolling.length);
        ring.lacks(bands, &scrolling.recorded, scrolling.length)
    }

    /// Where the layer `id` shows, `depth` layers down, or nowhere if it,
    /// or a layer it sits in, is gone or sits too deep.
    fn place(&self, id: LayerId, depth: usize) -> Option<Placed> {
        let layer = self.layers.get(&id)?;
        if depth > MOST_DEPTH {
            return None;
        }
        let parent = match layer.spec.parent {
            Some(parent) => Some((self.place(parent, depth + 1)?, &self.layers[&parent])),
            None => None,
        };
        let (x, mut y) = (layer.value(Property::X), layer.value(Property::Y));
        if let Some(constraint) = &layer.spec.constraint {
            let scroll = constraint.scroll(layer.spec.parent).and_then(|id| self.layers.get(&id));
            if let Some(scrolled) = scroll.and_then(Layer::scrolled) {
                y = constraint.place(f64::from(layer.spec.size.1), &scrolled);
            }
        }
        if let Some((_, parent)) = parent.filter(|(_, parent)| parent.spec.scrolling.is_some()) {
            // Inside a scroll layer, it sits on a row of the content, which the scroll moves.
            y -= parent.scroll() as f64;
        }
        let (scale, turn) = (layer.value(Property::Scale), layer.value(Property::Rotation));
        let local = if scale == 1.0 && turn == 0.0 {
            // Whole pixels, so that its pixels land as they are.
            Transform::translate(Vector::new(libm::round(x), libm::round(y)))
        } else {
            let (ax, ay) = layer.spec.anchor;
            Transform::translate(Vector::new(-ax, -ay))
                .then(&Transform::scale(scale))
                .then(&Transform::rotate(turn))
                .then(&Transform::translate(Vector::new(ax + x, ay + y)))
        };
        let transform = parent.map_or(local, |(placed, _)| local.then(&placed.transform));
        let (width, height) = (f64::from(layer.spec.size.0), f64::from(layer.spec.size.1));
        let shown = (
            layer.value(Property::ClipLeft).max(0.0),
            layer.value(Property::ClipTop).max(0.0),
            width - layer.value(Property::ClipRight).max(0.0),
            height - layer.value(Property::ClipBottom).max(0.0),
        );
        let within =
            parent.map_or(PixelRect::sized(self.size.0, self.size.1), |(placed, _)| placed.clip);
        let clip = around(&transform, shown).intersect(&within).unwrap_or_default();
        let opacity = layer.value(Property::Opacity).clamp(0.0, 1.0) as f32;
        let opacity = opacity * parent.map_or(1.0, |(placed, _)| placed.opacity);
        Some(Placed { transform, whole: whole(&transform), opacity, clip, scroll: layer.scroll() })
    }
}

/// What making a layer's pixels draws with.
struct Tools<'a> {
    renderer: &'a Renderer,
    workers: &'a dyn TileWorkers,
    pool: &'a mut Pool,
    reach: u32,
}

/// Brings the layer's pixels up to date, making them where `mode` asks.
fn make(layer: &mut Layer, placed: &Placed, mode: Mode, tools: Tools<'_>) {
    let Tools { renderer, workers, pool, reach } = tools;
    let own = matches!(mode, Mode::Layers { .. }) || placed.whole.is_none();
    let (width, height) = layer.spec.size;
    let Some(scrolling) = layer.spec.scrolling.clone() else {
        if layer.picture.is_none() {
            if !own {
                return;
            }
            layer.picture = Some(pool.take(width, height));
            layer.stale = Damage::all(width, height);
        }
        if let Some(picture) = &mut layer.picture
            && !layer.stale.is_empty()
            && let Some(mut pixels) = picture.pixels()
        {
            let content = Content::Scene { scene: &layer.spec.scene, at: (0, 0) };
            let piece = Piece { content, clip: None, opacity: 1.0 };
            renderer.draw_stack(&[piece], &mut pixels, layer.stale.rects(), workers);
            layer.stale.clear();
        }
        return;
    };
    if let Some(ring) = layer.ring.take_if(|ring| !ring.fits(width, height, reach)) {
        pool.give(ring.into_picture());
    }
    if layer.ring.is_none() {
        if !own {
            return;
        }
        layer.ring = Some(Ring::new(pool.take(width, Ring::rows_for(height, reach))));
        layer.stale.clear();
    }
    let Some(ring) = &mut layer.ring else { return };
    let scene = &layer.spec.scene;
    if !layer.stale.is_empty() {
        ring.redraw(renderer, scene, &scrolling.recorded, &layer.stale, workers);
        layer.stale.clear();
    }
    let beyond = if mode == (Mode::Layers { bands: true }) { reach } else { 0 };
    let bands = wanted(placed.scroll, u32::from(height), beyond, scrolling.length);
    ring.draw(renderer, scene, (&scrolling.recorded, scrolling.length), bands, workers);
}

/// Adds the pieces that draw the layer where `placed` puts it.
fn pieces<'a>(layer: &'a Layer, placed: &Placed, stack: &mut Vec<Piece<'a>>) {
    let clip = Some(placed.clip);
    let opacity = placed.opacity;
    let scene = &layer.spec.scene;
    let Some(scrolling) = &layer.spec.scrolling else {
        if let Some(picture) = &layer.picture {
            let content = Content::Picture { picture, transform: placed.transform };
            stack.push(Piece { content, clip, opacity });
        } else if let Some(at) = placed.whole {
            stack.push(Piece { content: Content::Scene { scene, at }, clip, opacity });
        }
        return;
    };
    let Some(ring) = &layer.ring else {
        if let Some((x, y)) = placed.whole {
            // The scene's row 0 is the content's row `recorded.start`.
            let top = i64::from(y) + i64::from(scrolling.recorded.start) - placed.scroll;
            let at = (x, i32::try_from(top).unwrap_or(i32::MAX));
            stack.push(Piece { content: Content::Scene { scene, at }, clip, opacity });
        }
        return;
    };
    let width = f64::from(layer.spec.size.0);
    for run in ring.runs(layer.rows_in_view()) {
        // The ring's row r holds the content's row r + shift, at the view's row r + shift - scroll.
        let down = (run.shift - placed.scroll) as f64;
        let transform = Transform::translate(Vector::new(0.0, down)).then(&placed.transform);
        let rows =
            (i64::from(run.rows.start) - placed.scroll, i64::from(run.rows.end) - placed.scroll);
        let shown = around(&placed.transform, (0.0, rows.0 as f64, width, rows.1 as f64));
        let Some(clip) = shown.intersect(&placed.clip) else { continue };
        let content = Content::Picture { picture: ring.picture(), transform };
        stack.push(Piece { content, clip: Some(clip), opacity });
    }
}

/// The window's pixels where the layer's scene changed since the last
/// frame, the layer placed as `placed` says.
fn changed_in_window(layer: &Layer, placed: &Placed) -> Damage {
    // A scroll layer's scene row 0 is the content's row `recorded.start`.
    let down = layer
        .spec
        .scrolling
        .as_ref()
        .map_or(0, |scrolling| i64::from(scrolling.recorded.start) - placed.scroll);
    let mut damage = Damage::new();
    for rect in layer.changed.rects() {
        let (x0, y0) = (f64::from(rect.x), (i64::from(rect.y) + down) as f64);
        let (x1, y1) = (f64::from(rect.right()), (i64::from(rect.bottom()) + down) as f64);
        if let Some(shown) = around(&placed.transform, (x0, y0, x1, y1)).intersect(&placed.clip) {
            damage.add(shown);
        }
    }
    damage
}

/// The whole pixels around the rectangle from (`x0`, `y0`) to (`x1`,
/// `y1`) once `transform` takes it.
fn around(transform: &Transform, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> PixelRect {
    if x0 >= x1 || y0 >= y1 {
        return PixelRect::default();
    }
    let corners =
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| transform.apply(Point::new(x, y)));
    let (mut left, mut top, mut right, mut bottom) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for corner in corners {
        (left, top) = (left.min(corner.x), top.min(corner.y));
        (right, bottom) = (right.max(corner.x), bottom.max(corner.y));
    }
    let edge = |value: f64| value.clamp(-1e9, 1e9) as i64;
    PixelRect::spanning(
        edge(libm::floor(left)),
        edge(libm::floor(top)),
        edge(libm::ceil(right)),
        edge(libm::ceil(bottom)),
    )
}

/// How far `transform` moves, where it moves by whole pixels alone.
fn whole(transform: &Transform) -> Option<(i32, i32)> {
    let [a, b, c, d, x, y] = transform.to_kurbo().as_coeffs();
    let whole = |value: f64| {
        (value.fract() == 0.0 && value.abs() <= f64::from(i32::MAX)).then_some(value as i32)
    };
    if (a, b, c, d) != (1.0, 0.0, 0.0, 1.0) {
        return None;
    }
    Some((whole(x)?, whole(y)?))
}

#[cfg(test)]
mod tests;
