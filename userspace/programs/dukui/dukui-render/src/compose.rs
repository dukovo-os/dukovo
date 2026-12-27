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

use crate::damage::{Damage, Spots};
use crate::geometry::{Point, Transform, Vector};
use crate::layer::{Change, Layer, LayerId, Pool, Property, Ring, Stir, rows_within, wanted};
use crate::live::LiveScene;
use crate::scene::Scene;
use crate::tiles::{Content, Piece, PixelRect, Pixels, Renderer, TileWorkers};
use crate::tuning::tuned;

mod under;

use under::Under;

/// The most layers deep one sits in others; one deeper is not drawn.
const MOST_DEPTH: usize = 16;

/// The farthest a property goes either way, a scroll's offset aside: past
/// any window's pixels, and far within what a frame's arithmetic holds.
pub const FARTHEST: f64 = 1.0e9;

/// `value` within [`FARTHEST`] either way; none if it is not finite.
fn bounded(value: f64) -> Option<f64> {
    value.is_finite().then(|| value.clamp(-FARTHEST, FARTHEST))
}

/// `value` within what `property` holds; none if it is not finite. A
/// scroll's offset goes as far as the longest content's last row.
fn held(property: Property, value: f64) -> Option<f64> {
    if property == Property::Scroll {
        return value.is_finite().then(|| value.clamp(-FARTHEST, f64::from(u32::MAX)));
    }
    bounded(value)
}

/// How many rows a scroll layer's recorded rows may fall short by from
/// rounding: of its view, its offset and its content, each to whole rows.
const ROUNDING: i64 = 4;

/// The part of the rows ahead of a scroll that may be missing before more
/// are asked for: one in so many. The UI thread records more no later than
/// that, or it would be asked at each frame.
pub const MISSING: u16 = 8;

/// The rows beyond the view of a scroll layer `view` rows tall that are
/// recorded and drawn ahead of need, on each side: the view's own height,
/// which is what the UI thread records, and at most `reach`.
fn ahead(reach: u32, view: u16) -> u32 {
    let share = tuned("ahead", 100).min(100) * u64::from(view) / 100;
    reach.min(u32::try_from(share).unwrap_or(reach))
}

/// The fewest pixels of a layer whose moves have the base's own pixels kept:
/// under a smaller one, such as a switch's knob or a spinner, the base is
/// soon drawn again.
const KEEPS_BASE: u64 = 128 * 128;

/// How a frame draws its layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Each layer from its own pixels, made now where they are missing;
    /// a scroll layer's rows beyond its view are left for
    /// [`Composer::make_next`], between frames.
    Layers,
    /// Straight into the buffer, as during a resize: no layer's pixels are
    /// made, save those of a layer scaled or turned, and a layer without
    /// them draws from its scene.
    Flat,
}

/// What sampling a frame found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sampled {
    /// The window's pixels the frame changes, but for `spots`.
    pub damage: Damage,
    /// Those that live scenes changed, where one did.
    pub spots: Option<Spots>,
    /// Whether every motion has arrived, so that no frame is due until the
    /// UI thread sends one.
    pub settled: bool,
    /// Whether a scroll layer's rows still move.
    pub scrolls: bool,
    /// Each layer's property whose motion arrived at this frame, for the
    /// UI thread to hear.
    pub arrived: Vec<(LayerId, Property)>,
    /// The content rows each scroll layer wants that its scene lacks, for
    /// the UI thread to record.
    pub wants: Vec<(LayerId, Range<u32>)>,
}

impl Sampled {
    /// The pixels the frame changes: rectangles that do not overlap.
    #[must_use]
    pub fn rects(&self) -> Vec<PixelRect> {
        let Some(spots) = &self.spots else { return self.damage.rects().to_vec() };
        let mut spots = spots.clone();
        self.damage.rects().iter().for_each(|rect| spots.add(*rect));
        spots.rects()
    }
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
    /// Whether it draws nothing itself. The layers in it may.
    blank: bool,
}

impl Placed {
    /// Whether it shows, or the layers in it, at all.
    fn shows(&self) -> bool {
        !self.clip.is_empty() && self.opacity > 0.0
    }

    /// Whether pixels of its own show.
    fn draws(&self) -> bool {
        self.shows() && !self.blank
    }

    /// The window's pixels that its own may change.
    fn covers(&self) -> PixelRect {
        if self.draws() { self.clip } else { PixelRect::default() }
    }
}

/// Whether pixels of the layer `id` showed at the frame that gave `placed`.
fn draws(placed: &BTreeMap<LayerId, Placed>, id: LayerId) -> bool {
    placed.get(&id).is_some_and(Placed::draws)
}

/// A window's base and layers, composed into its frames.
#[derive(Debug)]
pub struct Composer {
    size: (u16, u16),
    base: Arc<Scene>,
    layers: BTreeMap<LayerId, Layer>,
    order: Vec<LayerId>,
    pool: Pool,
    /// The most rows beyond a scroll layer's view drawn ahead of need.
    reach: u32,
    /// Damage from changes since the last sample.
    pending: Damage,
    /// What live scenes of the base changed since the last sample.
    spots: Option<Spots>,
    /// Where each layer showed at the last sample.
    placed: BTreeMap<LayerId, Placed>,
    /// The base's pixels, while there is a layer that moves over it.
    under: Option<Under>,
    /// Whether the base changed since the last sample.
    base_changed: bool,
    /// Whether the frame last sampled takes the base from `under`.
    base_kept: bool,
}

impl Composer {
    /// A window of `width` by `height` pixels drawing `base`, with no
    /// layers; its first frame draws all of it. Its scroll layers keep the
    /// rows of a view beyond theirs on each side, and at most `reach`, a
    /// screen's height.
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
            spots: None,
            placed: BTreeMap::new(),
            under: None,
            base_changed: false,
            base_kept: false,
        }
    }

    /// Its size in pixels.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// The value of `property` of `layer` at the last frame sampled, while
    /// the layer is there: where a motion that arrived came to rest.
    #[must_use]
    pub fn value(&self, layer: LayerId, property: Property) -> Option<f64> {
        self.layers.get(&layer).map(|layer| layer.value(property))
    }

    /// It becomes `width` by `height` pixels; its next frame draws all of
    /// it.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width, height);
        self.pending = Damage::all(width, height);
        self.spots = None;
        self.free_under();
        self.pool.bound_to_window(width, height);
    }

    /// Its scroll layers keep at most `reach` rows beyond their views.
    pub fn set_reach(&mut self, reach: u32) {
        self.reach = reach;
    }

    /// Its base becomes `base`, changed where `changed` says or all over.
    pub fn set_base(&mut self, base: Arc<Scene>, changed: Option<&Damage>) {
        self.base = base;
        let all = Damage::all(self.size.0, self.size.1);
        self.base_changes(changed.unwrap_or(&all).rects());
        match changed {
            Some(changed) => self.pending.join(changed),
            None => self.pending = all,
        }
    }

    fn base_changes(&mut self, within: &[PixelRect]) {
        self.base_changed = true;
        if let Some(under) = &mut self.under {
            within.iter().for_each(|rect| under.forget(*rect));
        }
    }

    /// Has `live`, which the window's base or a layer has in it, show
    /// `scene` from the next frame on, which draws what changes by it. Gives
    /// back what it showed, whose memory the next scene can be recorded in.
    pub fn show_live(&mut self, live: &LiveScene, scene: Arc<Scene>) -> Arc<Scene> {
        let last = live.show(scene);
        let now = live.shown();
        let change = (&*last, &*now);
        let (width, height) = self.size;
        let mut spots = self.spots.take().unwrap_or_else(|| Spots::new(width, height));
        self.base.mark_live(live, change, &mut spots);
        if !spots.is_empty() {
            self.base_changes(&spots.rects());
        }
        self.spots = (!spots.is_empty()).then_some(spots);
        for layer in self.layers.values_mut() {
            let mut damage = Damage::new();
            layer.spec.scene.mark_live(live, change, &mut damage);
            layer.stale.join(&damage);
            layer.changed.join(&damage);
        }
        last
    }

    /// Applies a change from the UI thread for the frame presented at
    /// `time`, from which a new motion starts.
    ///
    /// A target, value or velocity that is not finite is no change, and
    /// one farther than [`FARTHEST`], or for a scroll than the longest
    /// content, goes as far as that, so that no motion runs forever and no
    /// offset overflows.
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
            Change::Animate { layer, property, motion, target, velocity, delay } => {
                // None is no velocity given; a given one that is not finite is no change.
                let velocity = velocity.map_or(Some(None), |velocity| bounded(velocity).map(Some));
                if let (Some(layer), Some(target), Some(velocity)) =
                    (self.layers.get_mut(&layer), held(property, target), velocity)
                {
                    layer.animate(property, (motion, target, velocity, delay), time);
                }
            }
            Change::Jump { layer, property, value } => {
                if let (Some(layer), Some(value)) =
                    (self.layers.get_mut(&layer), held(property, value))
                {
                    layer.jump(property, value);
                }
            }
            Change::Shift { layer, property, by } => {
                if let (Some(layer), Some(by)) = (self.layers.get_mut(&layer), held(property, by)) {
                    layer.shift(property, by);
                }
            }
            Change::Order(order) => {
                // A layer that comes or goes changes its own place alone, as
                // a list's headers do at each scroll: only those that were
                // there before can change which of them covers another.
                let of_before = |order: &[LayerId]| -> Vec<LayerId> {
                    order.iter().copied().filter(|id| self.placed.contains_key(id)).collect()
                };
                if of_before(&order) != of_before(&self.order) {
                    for placed in self.placed.values() {
                        self.pending.add(placed.covers());
                    }
                }
                self.order = order;
            }
        }
    }

    /// Samples every motion at `time`, the predicted presentation time of
    /// the frame about to be drawn, and places every layer there: what
    /// the frame changes, whether anything still moves, and what rows
    /// scroll layers want. The frame that follows draws that damage.
    pub fn sample(&mut self, time: u64) -> Sampled {
        let mut stir = Stir::Still;
        let mut arrived = Vec::new();
        let mut properties = Vec::new();
        for (id, layer) in &mut self.layers {
            stir = stir.max(layer.sample(time, &mut properties));
            arrived.extend(properties.drain(..).map(|property| (*id, property)));
        }
        let mut damage = std::mem::take(&mut self.pending);
        let placed: BTreeMap<LayerId, Placed> =
            self.order.iter().filter_map(|&id| Some((id, self.place(id, 0)?))).collect();
        for (id, was) in &self.placed {
            if !placed.contains_key(id) {
                damage.add(was.covers());
            }
        }
        let mut wants = Vec::new();
        for (id, now) in &placed {
            let layer = &self.layers[id];
            match self.placed.get(id) {
                Some(was) if was == now && !layer.all_changed => {
                    if now.draws() {
                        damage.join(&changed_in_window(layer, now));
                    }
                }
                Some(was) => {
                    damage.add(was.covers());
                    damage.add(now.covers());
                }
                None => damage.add(now.covers()),
            }
            if let Some(scrolling) = &layer.spec.scrolling {
                let view = i64::from(layer.spec.size.1);
                let ahead = i64::from(ahead(self.reach, layer.spec.size.1));
                let rows = |ahead: i64| {
                    rows_within(now.scroll - ahead, now.scroll + view + ahead, scrolling.length)
                };
                // Rows are asked for a little after the first of them is
                // missing: a scroll has them recorded a few times a view and
                // not at each frame, and rounding never asks for a row more
                // than the UI thread records.
                let missing = (ahead / i64::from(MISSING)).max(ROUNDING);
                let needed = rows((ahead - missing).max(0));
                let recorded = &scrolling.recorded;
                if needed.start < recorded.start || needed.end > recorded.end {
                    wants.push((*id, rows(ahead)));
                }
            }
        }
        for layer in self.layers.values_mut() {
            layer.changed.clear();
            layer.all_changed = false;
        }
        self.keep_base(&placed);
        self.placed = placed;
        let damage = damage.within(PixelRect::sized(self.size.0, self.size.1));
        Sampled {
            damage,
            spots: self.spots.take(),
            settled: stir == Stir::Still,
            scrolls: stir == Stir::Scrolls,
            arrived,
            wants,
        }
    }

    /// Has the frame that places the layers at `placed` take the base from
    /// pixels of its own, if a large layer moves by itself while the base
    /// stays as it is. A scroll's layers cover the base, and what they carry
    /// with them is small.
    fn keep_base(&mut self, placed: &BTreeMap<LayerId, Placed>) {
        let counts = |(id, now): &(&LayerId, &Placed)| {
            let spec = &self.layers[*id].spec;
            let (width, height) = spec.size;
            let alone =
                spec.parent.is_none() && spec.scrolling.is_none() && spec.constraint.is_none();
            alone && now.shows() && u64::from(width) * u64::from(height) >= KEEPS_BASE
        };
        let mut large = placed.iter().filter(counts).peekable();
        let over = large.peek().is_some();
        let moved = large.any(|(id, now)| self.placed.get(id).is_some_and(|was| was != now));
        let changed = std::mem::take(&mut self.base_changed);
        self.base_kept = moved && !changed;
        if !over {
            self.free_under();
        }
    }

    /// Gives the memory of the base's own pixels to the pool.
    fn free_under(&mut self) {
        self.base_kept = false;
        if let Some(under) = self.under.take() {
            self.pool.give(under.into_picture());
        }
    }

    /// Draws the frame last sampled into `target`, over the pixels of the
    /// rectangles of `damage`, its layers as `mode` says.
    pub fn draw(
        &mut self,
        renderer: &Renderer,
        target: &mut Pixels<'_>,
        damage: &[PixelRect],
        mode: Mode,
        workers: &dyn TileWorkers,
    ) {
        for id in &self.order {
            let (Some(layer), Some(placed)) = (self.layers.get_mut(id), self.placed.get(id)) else {
                continue;
            };
            if placed.draws() {
                let tools = Tools { renderer, workers, pool: &mut self.pool, reach: self.reach };
                make(layer, placed, mode, tools);
            }
        }
        let base_kept = self.base_kept && mode == Mode::Layers;
        if base_kept {
            let under = self.under.get_or_insert_with(|| Under::new(self.size, &mut self.pool));
            under.draw(&self.base, damage, renderer, workers);
        }
        let base = match self.under.as_ref().filter(|_| base_kept) {
            Some(under) => under.piece(),
            None => {
                let content = Content::Scene { scene: &self.base, at: (0, 0) };
                Piece { content, clip: None, opacity: 1.0 }
            }
        };
        let mut stack = vec![base];
        let (roots, inside) = self.tree();
        for id in roots {
            self.stack_of(id, &inside, &mut stack);
        }
        renderer.draw_stack(&stack, target, damage, workers);
    }

    /// The layers drawn, as a tree: those in no layer that is drawn, in
    /// their order, and the layers drawn in each, in theirs.
    fn tree(&self) -> (Vec<LayerId>, BTreeMap<LayerId, Vec<LayerId>>) {
        let drawn = |id: &LayerId| self.placed.contains_key(id);
        let mut roots = Vec::new();
        let mut inside: BTreeMap<LayerId, Vec<LayerId>> = BTreeMap::new();
        for id in self.order.iter().filter(|id| drawn(id)) {
            match self.layers[id].spec.parent.filter(drawn) {
                Some(parent) => inside.entry(parent).or_default().push(*id),
                None => roots.push(*id),
            }
        }
        (roots, inside)
    }

    /// Adds the pieces that draw the layer `id` and those in it: one group
    /// for all of them if it is faded and holds any, so that its opacity
    /// fades them together and its own pixels do not show through theirs.
    fn stack_of<'a>(
        &'a self,
        id: LayerId,
        inside: &BTreeMap<LayerId, Vec<LayerId>>,
        stack: &mut Vec<Piece<'a>>,
    ) {
        let (Some(layer), Some(placed)) = (self.layers.get(&id), self.placed.get(&id)) else {
            return;
        };
        if !placed.shows() {
            return;
        }
        let opacity = layer.value(Property::Opacity).clamp(0.0, 1.0) as f32;
        let children = inside.get(&id).map_or(&[][..], Vec::as_slice);
        let grouped = opacity < 1.0 && !children.is_empty();
        let group = stack.len();
        if grouped {
            let content = Content::Group { members: 0 };
            stack.push(Piece { content, clip: Some(placed.clip), opacity });
        }
        if !placed.blank {
            pieces(layer, placed, if grouped { 1.0 } else { opacity }, stack);
        }
        for child in children {
            self.stack_of(*child, inside, stack);
        }
        if grouped {
            stack[group].content = Content::Group { members: stack.len() - group - 1 };
        }
    }

    /// Makes the pixels of the first layer that shows without them, or
    /// else draws one band of rows beyond a scroll layer's view, the one
    /// nearest it, as the render thread does between frames: each call is
    /// a small piece of work, so that a frame due soon is not held up.
    /// Returns whether any such work is left.
    pub fn make_next(&mut self, renderer: &Renderer, workers: &dyn TileWorkers) -> bool {
        let Some(id) = self.order.iter().find(|id| self.lacks(**id)).copied() else { return false };
        if let (Some(layer), Some(placed)) = (self.layers.get_mut(&id), self.placed.get(&id)) {
            let tools = Tools { renderer, workers, pool: &mut self.pool, reach: self.reach };
            if layer.ring.is_some() {
                next_band(layer, placed, &tools);
            } else {
                make(layer, placed, Mode::Layers, tools);
            }
        }
        self.lacking()
    }

    /// Whether every pixel of its frames covers all under the window: the
    /// window server then has nothing to blend, and nothing under the
    /// window to draw.
    #[must_use]
    pub fn covers(&self) -> bool {
        self.base.covers(self.size.0, self.size.1)
    }

    /// Whether a layer that shows lacks its pixels, or a scroll layer the
    /// rows beyond its view: work for [`Composer::make_next`].
    #[must_use]
    pub fn lacking(&self) -> bool {
        self.order.iter().any(|id| self.lacks(*id))
    }

    /// Gives the memory of every layer's pixels to the pool, as a resize
    /// starts: until it ends, layers draw straight from their scenes.
    pub fn flatten(&mut self) {
        self.free_under();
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
        self.free_under();
        for layer in self.layers.values_mut() {
            drop(layer.take_pixels());
        }
        self.pool.free();
    }

    /// Gives back the memory of the layers that did not show at the last
    /// frame, of the base's own pixels, and the pool's, as a window that shows does when memory is
    /// low.
    pub fn trim_unseen(&mut self) {
        for (id, layer) in &mut self.layers {
            if !draws(&self.placed, *id) {
                drop(layer.take_pixels());
            }
        }
        self.free_under();
        self.pool.free();
    }

    /// The bytes [`Composer::trim_unseen`] gives back.
    #[must_use]
    pub fn unseen_bytes(&self) -> usize {
        let unseen = self.layers.iter().filter(|(id, _)| !draws(&self.placed, **id));
        let unseen = unseen.map(|(_, layer)| layer.bytes()).sum::<usize>();
        unseen + self.under_bytes() + self.pool.bytes()
    }

    fn under_bytes(&self) -> usize {
        self.under.as_ref().map_or(0, Under::bytes)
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
        let layers = self.layers.values().map(Layer::bytes).sum::<usize>();
        layers + self.under_bytes() + self.pool.bytes()
    }

    /// Whether the layer shows without its pixels, or as a scroll layer
    /// without the rows beyond its view that its scene has.
    fn lacks(&self, id: LayerId) -> bool {
        let (Some(layer), Some(placed)) = (self.layers.get(&id), self.placed.get(&id)) else {
            return false;
        };
        if !placed.draws() {
            return false;
        }
        let Some(scrolling) = &layer.spec.scrolling else { return layer.picture.is_none() };
        let Some(ring) = &layer.ring else { return true };
        let view = u32::from(layer.spec.size.1);
        let ahead = ahead(self.reach, layer.spec.size.1);
        let bands = wanted(placed.scroll, view, ahead, scrolling.length);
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
        let whole = whole(&transform);
        let (scroll, blank) = (layer.scroll(), layer.is_blank());
        Some(Placed { transform, whole, opacity, clip, scroll, blank })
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
    let own = mode == Mode::Layers || placed.whole.is_none();
    let (width, height) = layer.spec.size;
    let ahead = ahead(reach, height);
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
    if let Some(ring) = layer.ring.take_if(|ring| !ring.fits(width, height, ahead)) {
        pool.give(ring.into_picture());
    }
    if layer.ring.is_none() {
        if !own {
            return;
        }
        layer.ring = Some(Ring::new(pool.take(width, Ring::rows_for(height, ahead))));
        layer.stale.clear();
    }
    let Some(ring) = &mut layer.ring else { return };
    let scene = &layer.spec.scene;
    if !layer.stale.is_empty() {
        ring.redraw(
            renderer,
            scene,
            (&scrolling.recorded, scrolling.length),
            &layer.stale,
            workers,
        );
        layer.stale.clear();
    }
    let bands = wanted(placed.scroll, u32::from(height), 0, scrolling.length);
    ring.draw(renderer, scene, (&scrolling.recorded, scrolling.length), bands, workers);
}

/// Draws the band beyond the scroll layer's view, of those drawn ahead,
/// that is nearest the view and not held, if one is.
fn next_band(layer: &mut Layer, placed: &Placed, tools: &Tools<'_>) {
    let &Tools { renderer, workers, reach, .. } = tools;
    let (Some(scrolling), Some(ring)) = (&layer.spec.scrolling, &mut layer.ring) else { return };
    let scene = &layer.spec.scene;
    let recorded = (&scrolling.recorded, scrolling.length);
    if !layer.stale.is_empty() {
        ring.redraw(renderer, scene, recorded, &layer.stale, workers);
        layer.stale.clear();
    }
    let view = u32::from(layer.spec.size.1);
    let shown = wanted(placed.scroll, view, 0, scrolling.length);
    let ahead = ahead(reach, layer.spec.size.1);
    let bands = wanted(placed.scroll, view, ahead, scrolling.length);
    if let Some(band) = ring.nearest_lacking(bands, &shown, recorded) {
        ring.draw(renderer, scene, recorded, band..band + 1, workers);
    }
}

/// Adds the pieces that draw the layer where `placed` puts it.
/// `opacity` is its own, as the groups it is in fade it with the layers
/// it is in.
fn pieces<'a>(layer: &'a Layer, placed: &Placed, opacity: f32, stack: &mut Vec<Piece<'a>>) {
    let clip = Some(placed.clip);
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
    let recorded = &scrolling.recorded;
    let from_scene = placed.whole.map(|(x, y)| {
        // The scene's row 0 is the content's row `recorded.start`.
        let top = i64::from(y) + i64::from(recorded.start) - placed.scroll;
        Content::Scene { scene, at: (x, i32::try_from(top).unwrap_or(i32::MAX)) }
    });
    let Some(ring) = &layer.ring else {
        stack.extend(from_scene.map(|content| Piece { content, clip, opacity }));
        return;
    };
    let width = f64::from(layer.spec.size.0);
    let shown = |rows: &Range<u32>| {
        let [top, bottom] = [rows.start, rows.end].map(|row| i64::from(row) - placed.scroll);
        around(&placed.transform, (0.0, top as f64, width, bottom as f64)).intersect(&placed.clip)
    };
    // A band that the scene has only a part of, as at the ends of the rows
    // that a jump has recorded first, is not in the ring: what there is of
    // it shows from the scene.
    if let Some(content) = from_scene {
        for gap in ring.gaps(layer.rows_in_view()) {
            let rows = gap.start.max(recorded.start)..gap.end.min(recorded.end);
            let Some(clip) = shown(&rows).filter(|_| !rows.is_empty()) else { continue };
            stack.push(Piece { content, clip: Some(clip), opacity });
        }
    }
    for run in ring.runs(layer.rows_in_view()) {
        // The ring's row r holds the content's row r + shift, at the view's row r + shift - scroll.
        let down = (run.shift - placed.scroll) as f64;
        let transform = Transform::translate(Vector::new(0.0, down)).then(&placed.transform);
        let Some(clip) = shown(&run.rows) else { continue };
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
